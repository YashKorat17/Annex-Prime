package app

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net/http"
	"regexp"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Printing with AnnexPrime Printing, the Windows desktop app beside a shop's printers. The app signs in once
// (printer.go) and keeps a stream open to /api/printer/events; the web app sends it print jobs here. A job is either
// ready content (html, text, receipt, image, pdf, raw) or a layout (printing_layouts, made in the app's designer)
// with the data its layout type's variables name (printvars.go). The web app's side is /api/printing/*: the
// company's printing computers, its jobs and its layouts.

// PrintingDevice is a computer running AnnexPrime Printing for a company. It is made when the app signs in (by the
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
}

// DeviceInput represents real-time data received from a hardware port (scale, scanner, sensor).
type DeviceInput struct {
	DeviceID     string    `bson:"dev_id,omitempty" json:"deviceId"`
	DeviceName   string    `bson:"dev_name,omitempty" json:"deviceName,omitempty"`
	Port         string    `bson:"port" json:"port"`
	RawValue     string    `bson:"raw" json:"rawValue"`
	TrimmedValue string    `bson:"trimmed" json:"trimmedValue"`
	NumericValue float64   `bson:"num,omitempty" json:"numericValue,omitempty"`
	Unit         string    `bson:"unit,omitempty" json:"unit,omitempty"`
	Timestamp    time.Time `bson:"at" json:"timestamp"`
}

// PrintJob is one print job for one printing computer, in the shape AnnexPrime Printing reads (its jobs.js).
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
	// printing_files; the app downloads it from /api/printer/jobs/:id/file with its token. FileType is its type.
	File      bool             `bson:"file,omitempty" json:"file,omitempty"`
	FileType  string           `bson:"f_type,omitempty" json:"fileType,omitempty"`
	Size      int64            `bson:"size,omitempty" json:"size,omitempty"`
	Layout    *PrintingLayout  `bson:"layout,omitempty" json:"layout,omitempty"`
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

// PrintingLayout is a printout drawn in AnnexPrime Printing's designer: elements placed in millimetres on a page of
// one layout type (printvars.go), printing that type's variables. Presets (preset-…) are built in and read-only; a
// company's own are saved here. IsDefault: the layout a job of its type prints with when it names none; with no
// default of the company's own, the type's preset is.
type PrintingLayout struct {
	ID        string          `bson:"_id,omitempty" json:"id"`
	TenantID  string          `bson:"tid,omitempty" json:"-"`
	Name      string          `bson:"name,omitempty" json:"name"`
	Type      string          `bson:"type,omitempty" json:"type"`
	Paper     string          `bson:"paper,omitempty" json:"paper"` // label, roll or sheet
	WidthMm   float64         `bson:"w_mm,omitempty" json:"widthMm"`
	HeightMm  float64         `bson:"h_mm,omitempty" json:"heightMm"` // 0: as tall as what it prints (a roll)
	Margins   MarginsConfig   `bson:"mrg" json:"margins"`
	IsDefault bool            `bson:"is_def,omitempty" json:"isDefault"`
	Preset    bool            `bson:"-" json:"preset,omitempty"`
	Hidden    bool            `bson:"-" json:"hidden,omitempty"` // a built-in the company removed from its list
	Elements  []LayoutElement `bson:"elements,omitempty" json:"elements"`
	UpdatedBy string          `bson:"u_by,omitempty" json:"updatedBy,omitempty"`
	CreatedAt time.Time       `bson:"c_at,omitempty" json:"createdAt,omitzero"`
	UpdatedAt time.Time       `bson:"u_at,omitempty" json:"updatedAt,omitzero"`
}

// LayoutElement is one thing on a layout, placed in mm from the page's top left corner.
//   - text: Value, which may name variables as {{key}} ("Net: {{netWeight}} g").
//   - field: Label, then the variable Field's value, then Suffix ("Net Wt : 4.510 g").
//   - qrcode, barcode: a QR code or barcode of the variable Field, or of Value (with {{key}}) when Field is blank.
//   - table: the list variable Field, one row an item, in Columns.
//   - line (along its longer side), box: drawn Stroke mm thick.
//   - image: the picture at the URL Value or in the variable Field.
type LayoutElement struct {
	ID          string        `bson:"id" json:"id"`
	Type        string        `bson:"type" json:"type"`
	Field       string        `bson:"field,omitempty" json:"field,omitempty"`
	Label       string        `bson:"label,omitempty" json:"label,omitempty"`
	Value       string        `bson:"val,omitempty" json:"value,omitempty"`
	Suffix      string        `bson:"suf,omitempty" json:"suffix,omitempty"`
	X           float64       `bson:"x" json:"x"`
	Y           float64       `bson:"y" json:"y"`
	Width       float64       `bson:"w" json:"width"`
	Height      float64       `bson:"h" json:"height"`
	FontSize    float64       `bson:"font_size,omitempty" json:"fontSize,omitempty"` // points
	FontWeight  string        `bson:"weight,omitempty" json:"fontWeight,omitempty"`  // normal or bold
	Align       string        `bson:"align,omitempty" json:"align,omitempty"`        // left, center or right
	Rotate      int           `bson:"rot,omitempty" json:"rotate,omitempty"`         // 0, 90, 180 or 270
	Stroke      float64       `bson:"stroke,omitempty" json:"stroke,omitempty"`      // line and box, mm
	Upper       bool          `bson:"upper,omitempty" json:"upper,omitempty"`        // capital letters
	BarcodeType string        `bson:"barcode_type,omitempty" json:"barcodeType,omitempty"`
	ShowValue   bool          `bson:"show_val,omitempty" json:"showValue,omitempty"` // barcode: its text under the bars
	Columns     []TableColumn `bson:"cols,omitempty" json:"columns,omitempty"`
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

// onlineDevices says, in one Redis round trip, which of the computers have their live stream open now.
func (a *App) onlineDevices(ctx context.Context, list []PrintingDevice) []bool {
	out := make([]bool, len(list))
	if len(list) == 0 {
		return out
	}
	pipe := a.redis.Pipeline()
	checks := make([]*redis.IntCmd, len(list))
	for i, d := range list {
		checks[i] = pipe.Exists(ctx, a.printDeviceKey(d.TenantID, d.ID))
	}
	_, _ = pipe.Exec(ctx)
	for i, cmd := range checks {
		out[i] = cmd.Val() > 0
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
	ok(c, 200, dev.Name+" removed; AnnexPrime Printing there is signed out", nil)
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
			return dev, businessError(dev.Name + " is signed out of AnnexPrime Printing; sign in there again")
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
	return dev, businessError("No computer is signed in to AnnexPrime Printing. Install it beside your printer and sign in there.")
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
		if _, err = a.db.Collection("printing_files").InsertOne(ctx, file); err != nil {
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

// updatePrintRoutes: PATCH /company {printRoutes: {via, invoice, payment, statement}} saves where Print sends each
// kind of document and the layout (print structure) it prints with; a route with no layout prints the app's own PDF.
func (a *App) updatePrintRoutes(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	var in PrintRoutes
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid print settings", err)
		return
	}
	if in.Via != "" && in.Via != "app" {
		fail(c, 400, "Print on AnnexPrime Printing or in this browser")
		return
	}
	tid, ctx := tenant(c), c.Request.Context()
	for _, r := range []struct {
		route *PrintRoute
		types []string
		name  string
	}{{&in.Invoice, []string{"invoice", "retail"}, "Invoices"}, {&in.Payment, []string{"payment"}, "Payments"}, {&in.Statement, []string{"statement"}, "Statements"}} {
		r.route.LayoutID, r.route.DeviceID, r.route.Printer = strings.TrimSpace(r.route.LayoutID), strings.TrimSpace(r.route.DeviceID), shortText(r.route.Printer, 200)
		// "default": the type's default layout, as AnnexPrime Printing's Layouts page marks it (its star).
		if r.route.LayoutID != "" && r.route.LayoutID != "default" {
			layout, err := a.findLayout(ctx, tid, r.route.LayoutID, "")
			if err != nil {
				operationError(c, err)
				return
			}
			if !slices.Contains(r.types, layout.Type) {
				fail(c, 400, r.name+" print with "+strings.Join(r.types, " or ")+" layouts; "+layout.Name+" is a "+layout.Type+" layout")
				return
			}
		}
		if r.route.DeviceID == "" {
			continue
		}
		var dev PrintingDevice
		if err := a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": r.route.DeviceID, "tid": tid}).Decode(&dev); err != nil {
			if errors.Is(err, mongo.ErrNoDocuments) {
				fail(c, 400, "That printing computer is no longer there; choose another")
				return
			}
			dbError(c, err)
			return
		}
		if r.route.Printer != "" && !slices.ContainsFunc(dev.Printers, func(p PrinterInfo) bool { return p.Name == r.route.Printer }) {
			fail(c, 400, dev.Name+" has no printer named "+r.route.Printer)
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

// listPrintJobs: GET /printing/jobs, the company's latest 50 jobs.
func (a *App) listPrintJobs(c *gin.Context) {
	a.sendJobs(c, bson.M{"tid": tenant(c)})
}

func (a *App) sendJobs(c *gin.Context, filter bson.M) {
	ctx := c.Request.Context()
	var list []PrintJob
	cur, err := a.db.Collection("printing_jobs").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(50).SetProjection(bson.M{"data": 0, "layout": 0, "content": 0, "url": 0}))
	if err == nil {
		err = cur.All(ctx, &list)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	if list == nil {
		list = []PrintJob{}
	}
	ok(c, 200, fmt.Sprintf("%d print job(s)", len(list)), list)
}

// ----- layouts -----

// el, field and text build the presets' elements.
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

func textEl(id, value string, x, y, w, h, size float64, bold bool, align string) LayoutElement {
	e := el(id, "text", "", x, y, w, h)
	e.Value, e.FontSize, e.Align = value, size, align
	if bold {
		e.FontWeight = "bold"
	}
	return e
}

func lineEl(id string, x, y, w, h float64) LayoutElement {
	e := el(id, "line", "", x, y, w, h)
	e.Stroke = 0.3
	return e
}

func tableEl(id, field string, x, y, w, h, size float64, cols ...TableColumn) LayoutElement {
	e := el(id, "table", field, x, y, w, h)
	e.FontSize, e.Columns = size, cols
	return e
}

func col(field, label string, width float64, align string) TableColumn {
	return TableColumn{Field: field, Label: label, Width: width, Align: align}
}

// presetLayouts are the built-in layouts, one or more a type; a company duplicates one to change it.
func presetLayouts() []PrintingLayout {
	m := func(v float64) MarginsConfig { return MarginsConfig{Top: v, Right: v, Bottom: v, Left: v} }
	tail := fieldEl("p9", "size", "SIZE ", 45.6, 0, 4.4, 25, 6, true, "center")
	tail.Rotate = 270
	barcode := el("k3", "barcode", "code", 3, 14, 44, 9)
	barcode.BarcodeType, barcode.ShowValue = "CODE128", true
	return []PrintingLayout{
		{
			ID: "preset-product-50x25", Name: "Product tag 50 × 25 mm", Type: "product", Paper: "label", WidthMm: 50, HeightMm: 25,
			Elements: []LayoutElement{
				fieldEl("p1", "name", "", 1, 0.8, 44, 4.6, 10, true, "center"),
				fieldEl("p2", "grossWeight", "Gross Wt :", 1, 6.5, 30, 3.6, 7, false, "left"),
				fieldEl("p3", "lessWeight", "Less Wt :", 1, 10.2, 30, 3.6, 7, false, "left"),
				fieldEl("p4", "netWeight", "Net Wt :", 1, 13.9, 30, 3.6, 7, true, "left"),
				fieldEl("p5", "mark", "", 1, 19.2, 30, 4.4, 10, true, "center"),
				el("p6", "qrcode", "qrCode", 32.5, 6.2, 11, 11),
				fieldEl("p7", "code", "", 31.5, 18, 13, 3, 5.5, false, "center"),
				lineEl("p8", 45.2, 0, 0.3, 25),
				tail,
			},
		},
		{
			ID: "preset-rack-50x25", Name: "Rack label 50 × 25 mm", Type: "rack", Paper: "label", WidthMm: 50, HeightMm: 25, Margins: m(1),
			Elements: []LayoutElement{
				fieldEl("k1", "name", "", 1, 1, 31, 6, 11, true, "left"),
				fieldEl("k2", "group", "", 1, 7.5, 31, 4, 7, false, "left"),
				fieldEl("k4", "code", "", 1, 12, 31, 4, 8, true, "left"),
				fieldEl("k5", "metal", "", 1, 17, 31, 4, 7, false, "left"),
				el("k6", "qrcode", "qrCode", 33, 2, 15, 15),
				fieldEl("k7", "touchRange", "", 32, 18.5, 17, 3.5, 6, false, "center"),
			},
		},
		{
			ID: "preset-product-barcode-50x25", Name: "Product barcode 50 × 25 mm", Type: "product", Paper: "label", WidthMm: 50, HeightMm: 25, Margins: m(1),
			Elements: []LayoutElement{
				fieldEl("k1", "name", "", 2, 1.5, 46, 5, 9, true, "center"),
				fieldEl("k2", "netWeight", "Net ", 2, 7.5, 22, 4, 7, false, "left"),
				fieldEl("k4", "touch", "Touch ", 26, 7.5, 22, 4, 7, false, "right"),
				barcode,
			},
		},
		{
			ID: "preset-customer-100x50", Name: "Customer address 100 × 50 mm", Type: "customer", Paper: "label", WidthMm: 100, HeightMm: 50, Margins: m(3),
			Elements: []LayoutElement{
				textEl("c1", "To", 4, 4, 30, 4, 7, false, "left"),
				fieldEl("c2", "name", "", 4, 8, 70, 7, 13, true, "left"),
				fieldEl("c3", "businessName", "", 4, 15, 70, 5, 9, false, "left"),
				textEl("c4", "{{address}}\n{{city}}, {{state}}", 4, 20.5, 70, 12, 9, false, "left"),
				fieldEl("c5", "phone", "Phone: ", 4, 33.5, 70, 4.5, 9, false, "left"),
				fieldEl("c6", "gstin", "GSTIN: ", 4, 38.5, 70, 4.5, 8, false, "left"),
				el("c7", "qrcode", "qrCode", 76, 22, 20, 20),
			},
		},
		{
			ID: "preset-retail-80", Name: "Retail bill 80 mm roll", Type: "retail", Paper: "roll", WidthMm: 80, Margins: m(2),
			Elements: []LayoutElement{
				fieldEl("r1", "companyName", "", 2, 1, 72, 6, 13, true, "center"),
				textEl("r2", "{{companyAddress}}, {{companyCity}}\nPhone {{companyPhone}}", 2, 7.5, 72, 8, 7.5, false, "center"),
				fieldEl("r3", "companyGstin", "GSTIN: ", 2, 15.5, 72, 4, 7.5, false, "center"),
				lineEl("r4", 2, 20.5, 72, 0.3),
				fieldEl("r5", "number", "Bill: ", 2, 22, 36, 4, 8, true, "left"),
				fieldEl("r6", "date", "", 38, 22, 36, 4, 8, false, "right"),
				fieldEl("r7", "buyerName", "Buyer: ", 2, 26.5, 72, 4, 8, false, "left"),
				lineEl("r8", 2, 31.5, 72, 0.3),
				tableEl("r9", "lines", 2, 33, 72, 12, 7.5, col("description", "Item", 44, "left"), col("net", "Net g", 22, "right"), col("amount", "Amount", 34, "right")),
				lineEl("r10", 2, 46, 72, 0.3),
				fieldEl("r11", "subtotal", "Amount  ", 2, 47.5, 72, 4, 8, false, "right"),
				fieldEl("r12", "tax", "GST  ", 2, 51.5, 72, 4, 8, false, "right"),
				fieldEl("r13", "total", "TOTAL  ", 2, 56, 72, 6, 11, true, "right"),
				fieldEl("r14", "paid", "Paid  ", 2, 62.5, 72, 4, 8, false, "right"),
				fieldEl("r15", "due", "Due  ", 2, 66.5, 72, 4, 8, true, "right"),
				el("r16", "qrcode", "upiQr", 27, 72, 22, 22),
				textEl("r17", "Thank you! Visit again.", 2, 95.5, 72, 4.5, 8, false, "center"),
			},
		},
		{
			ID: "preset-invoice-pdf-best", Name: "Best PDF Layout · Tax Invoice & Estimate", Type: "invoice", Paper: "sheet", WidthMm: 210, HeightMm: 297, Margins: m(8),
			Elements: []LayoutElement{
				fieldEl("bp1", "companyName", "", 8, 8, 110, 8, 16, true, "left"),
				textEl("bp2", "{{companyAddress}}, {{companyCity}}, {{companyState}}\nPhone: {{companyPhone}} · Email: {{companyEmail}}\nGSTIN: {{companyGstin}}", 8, 18, 110, 15, 8.5, false, "left"),
				fieldEl("bp3", "title", "", 122, 8, 80, 8, 15, true, "right"),
				textEl("bp4", "Invoice No: {{number}}\nDate: {{date}}\nDue Date: {{dueDate}}\nReverse Charge: No", 122, 18, 80, 16, 8.5, false, "right"),
				lineEl("bp5", 8, 36, 194, 0.4),
				textEl("bp6", "BILLED TO / CUSTOMER DETAILS", 8, 38, 95, 4, 7.5, true, "left"),
				textEl("bp7", "DOCUMENT & SHIPPING DETAILS", 107, 38, 95, 4, 7.5, true, "left"),
				fieldEl("bp8", "partyName", "", 8, 43, 95, 5, 11, true, "left"),
				textEl("bp9", "{{partyAddress}}, {{partyCity}}, {{partyState}}\nPhone: {{partyPhone}}\nGSTIN: {{partyGstin}}", 8, 49, 95, 14, 8.5, false, "left"),
				textEl("bp10", "Place of Supply: {{partyState}}\nTransport: Direct / Hand Delivery\nTerms: Net 30 Days", 107, 43, 95, 14, 8.5, false, "left"),
				el("bp11", "qrcode", "qrCode", 182, 42, 20, 20),
				lineEl("bp12", 8, 66, 194, 0.4),
				tableEl("bp13", "lines", 8, 68, 194, 112, 8.5, col("no", "#", 6, "center"), col("description", "Description of Goods", 44, "left"), col("hsn", "HSN", 12, "center"),
					col("weight", "Gross g", 18, "right"), col("net", "Net g", 18, "right"), col("touch", "Touch", 14, "right"), col("fine", "Fine g", 16, "right"), col("rate", "Rate/g", 20, "right"), col("amount", "Amount (INR)", 26, "right")),
				lineEl("bp14", 8, 182, 194, 0.3),
				fieldEl("bp15", "subtotal", "Taxable Subtotal  ", 114, 185, 88, 5, 9, false, "right"),
				fieldEl("bp16", "cgst", "CGST (1.5%)  ", 114, 191, 88, 4.5, 8.5, false, "right"),
				fieldEl("bp17", "sgst", "SGST (1.5%)  ", 114, 196, 88, 4.5, 8.5, false, "right"),
				fieldEl("bp18", "igst", "IGST (3.0%)  ", 114, 201, 88, 4.5, 8.5, false, "right"),
				fieldEl("bp19", "total", "TOTAL (INR)  ", 114, 207, 88, 7, 13, true, "right"),
				fieldEl("bp20", "amountWords", "Amount in Words: ", 8, 185, 104, 9, 8.5, true, "left"),
				el("bp21", "qrcode", "upiQr", 8, 196, 26, 26),
				textEl("bp22", "Bank Details:\nBank: {{bankName}}\nA/c: {{bankAccount}}\nIFSC: {{bankIfsc}}", 36, 197, 76, 15, 8, false, "left"),
				lineEl("bp23", 8, 226, 194, 0.3),
				textEl("bp24", "TERMS & CONDITIONS:\n{{terms}}", 8, 229, 110, 20, 7.5, false, "left"),
				textEl("bp25", "For {{companyName}}\n\n\n_______________________\nAuthorised Signatory", 130, 245, 72, 22, 9, false, "right"),
			},
		},
		{
			ID: "preset-invoice-a4", Name: "Invoice A4", Type: "invoice", Paper: "sheet", WidthMm: 210, HeightMm: 297, Margins: m(10),
			Elements: []LayoutElement{
				fieldEl("i1", "companyName", "", 10, 10, 120, 9, 18, true, "left"),
				textEl("i2", "{{companyAddress}}, {{companyCity}}, {{companyState}}\nPhone {{companyPhone}} · {{companyEmail}}\nGSTIN {{companyGstin}}", 10, 20, 120, 15, 9, false, "left"),
				fieldEl("i3", "title", "", 130, 10, 70, 8, 15, true, "right"),
				fieldEl("i4", "number", "No. ", 130, 20, 70, 5, 10, true, "right"),
				fieldEl("i5", "date", "Date ", 130, 25.5, 70, 5, 9, false, "right"),
				fieldEl("i6", "dueDate", "Due ", 130, 31, 70, 5, 9, false, "right"),
				lineEl("i7", 10, 38, 190, 0.4),
				textEl("i8", "Bill to", 10, 41, 60, 4.5, 8, false, "left"),
				fieldEl("i9", "partyName", "", 10, 45.5, 120, 6, 12, true, "left"),
				textEl("i10", "{{partyAddress}}, {{partyCity}}, {{partyState}}\nPhone {{partyPhone}} · GSTIN {{partyGstin}}", 10, 52, 130, 10, 9, false, "left"),
				el("i11", "qrcode", "qrCode", 180, 41, 20, 20),
				tableEl("i12", "lines", 10, 66, 190, 120, 9, col("no", "#", 5, "left"), col("description", "Product", 27, "left"), col("hsn", "HSN", 8, "left"),
					col("weight", "Weight", 10, "right"), col("net", "Net", 10, "right"), col("touch", "Touch", 8, "right"), col("fine", "Fine", 9, "right"), col("rate", "Rate", 10, "right"), col("amount", "Amount", 13, "right")),
				fieldEl("i13", "subtotal", "Amount  ", 120, 190, 80, 5, 9.5, false, "right"),
				fieldEl("i14", "cgst", "CGST  ", 120, 195.5, 80, 5, 9.5, false, "right"),
				fieldEl("i15", "sgst", "SGST  ", 120, 201, 80, 5, 9.5, false, "right"),
				fieldEl("i16", "igst", "IGST  ", 120, 206.5, 80, 5, 9.5, false, "right"),
				fieldEl("i17", "total", "Total  ", 120, 213, 80, 7, 13, true, "right"),
				el("i18", "qrcode", "upiQr", 10, 190, 28, 28),
				textEl("i19", "Bank {{bankName}}\nA/c {{bankAccount}} · IFSC {{bankIfsc}}", 42, 192, 75, 12, 8.5, false, "left"),
				fieldEl("i20", "terms", "", 10, 235, 120, 20, 8, false, "left"),
				textEl("i21", "For {{companyName}}\n\n\nAuthorised signatory", 140, 250, 60, 22, 9, false, "right"),
			},
		},
		{
			ID: "preset-payment-80", Name: "Payment receipt 80 mm roll", Type: "payment", Paper: "roll", WidthMm: 80, Margins: m(2),
			Elements: []LayoutElement{
				fieldEl("y1", "companyName", "", 2, 1, 72, 6, 13, true, "center"),
				fieldEl("y2", "companyPhone", "Phone ", 2, 7.5, 72, 4, 7.5, false, "center"),
				lineEl("y3", 2, 12.5, 72, 0.3),
				textEl("y4", "Payment {{direction}}", 2, 14, 72, 5, 10, true, "center"),
				fieldEl("y5", "number", "No. ", 2, 20, 36, 4, 8, false, "left"),
				fieldEl("y6", "date", "", 38, 20, 36, 4, 8, false, "right"),
				fieldEl("y7", "partyName", "From/To: ", 2, 25, 72, 4.5, 9, true, "left"),
				lineEl("y8", 2, 30.5, 72, 0.3),
				fieldEl("y9", "amount", "Amount  ", 2, 32, 72, 6, 12, true, "right"),
				fieldEl("y10", "methods", "Paid by  ", 2, 38.5, 72, 4, 8, false, "right"),
				fieldEl("y11", "fine", "Fine  ", 2, 43, 72, 4, 8, false, "right"),
				fieldEl("y12", "balanceAfter", "Balance now  ", 2, 48, 72, 4.5, 9, true, "right"),
				fieldEl("y13", "notes", "", 2, 54, 72, 8, 7.5, false, "left"),
			},
		},
		{
			ID: "preset-statement-a4", Name: "Statement A4", Type: "statement", Paper: "sheet", WidthMm: 210, HeightMm: 297, Margins: m(10),
			Elements: []LayoutElement{
				fieldEl("s1", "companyName", "", 10, 10, 120, 9, 17, true, "left"),
				textEl("s2", "{{companyAddress}}, {{companyCity}}, {{companyState}}\nPhone {{companyPhone}} · GSTIN {{companyGstin}}", 10, 20, 120, 10, 8.5, false, "left"),
				fieldEl("s3", "title", "", 130, 10, 70, 8, 14, true, "right"),
				fieldEl("s4", "number", "", 130, 19, 70, 5, 9.5, true, "right"),
				fieldEl("s5", "period", "", 110, 24.5, 90, 5, 8.5, false, "right"),
				lineEl("s6", 10, 33, 190, 0.4),
				fieldEl("s7", "partyName", "", 10, 36, 120, 6, 12, true, "left"),
				textEl("s8", "{{partyAddress}}, {{partyCity}}, {{partyState}}\nPhone {{partyPhone}} · GSTIN {{partyGstin}}", 10, 42.5, 130, 10, 8.5, false, "left"),
				el("s9", "qrcode", "qrCode", 182, 35, 18, 18),
				fieldEl("s10", "opening", "Opening  ", 10, 57, 45, 5, 9, true, "left"),
				fieldEl("s11", "debits", "Debits  ", 58, 57, 45, 5, 9, false, "left"),
				fieldEl("s12", "credits", "Credits  ", 106, 57, 45, 5, 9, false, "left"),
				fieldEl("s13", "closing", "Closing  ", 150, 57, 50, 5, 9, true, "right"),
				lineEl("s14", 10, 64, 190, 0.3),
				tableEl("s15", "entries", 10, 66, 190, 190, 8.5, col("date", "Date", 13, "left"), col("reference", "Reference", 15, "left"), col("description", "Particulars", 26, "left"),
					col("fine", "Fine g", 10, "right"), col("debit", "Debit", 12, "right"), col("credit", "Credit", 12, "right"), col("balance", "Balance", 12, "right")),
				fieldEl("s16", "notes", "", 10, 262, 120, 10, 7.5, false, "left"),
				textEl("s17", "For {{companyName}}\n\n\nAuthorised signatory", 140, 262, 60, 22, 9, false, "right"),
			},
		},
		{
			ID: "preset-work-80", Name: "Work slip 80 mm roll", Type: "work", Paper: "roll", WidthMm: 80, Margins: m(2),
			Elements: []LayoutElement{
				fieldEl("w1", "companyName", "", 2, 1, 72, 6, 12, true, "center"),
				textEl("w2", "Work slip · {{workType}}", 2, 7.5, 72, 5, 9.5, true, "center"),
				fieldEl("w3", "number", "No. ", 2, 13.5, 36, 4, 8, false, "left"),
				fieldEl("w4", "date", "", 38, 13.5, 36, 4, 8, false, "right"),
				fieldEl("w5", "employeeName", "To: ", 2, 18.5, 72, 4.5, 9, true, "left"),
				lineEl("w6", 2, 24, 72, 0.3),
				tableEl("w7", "products", 2, 25.5, 72, 10, 7.5, col("name", "Product", 56, "left"), col("weight", "Weight", 24, "right"), col("touch", "Touch", 20, "right")),
				lineEl("w8", 2, 36.5, 72, 0.3),
				fieldEl("w9", "weight", "Weight given  ", 2, 38, 72, 4.5, 9, true, "right"),
				fieldEl("w10", "pieces", "Pieces  ", 2, 42.5, 72, 4, 8, false, "right"),
				fieldEl("w11", "returnDate", "Back by  ", 2, 47, 72, 4, 8, false, "right"),
				el("w12", "qrcode", "qrCode", 29, 52.5, 18, 18),
				textEl("w13", "Signature ____________________", 2, 72, 72, 5, 8, false, "center"),
			},
		},
	}
}

// findLayout is a layout of the company or a preset by its ID; with none, the default layout of typeKey.
func (a *App) findLayout(ctx context.Context, tid, id, typeKey string) (PrintingLayout, error) {
	var layout PrintingLayout
	if id == "" && typeKey == "" {
		return layout, businessError("Name the layout to print with")
	}
	if id != "" {
		for _, p := range presetLayouts() {
			if p.ID == id {
				p.Preset = true
				return p, nil
			}
		}
		err := a.db.Collection("printing_layouts").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&layout)
		if errors.Is(err, mongo.ErrNoDocuments) {
			return layout, businessError("That layout is no longer there; choose another")
		}
		return layout, err
	}
	if _, found := layoutTypeOf(typeKey); !found {
		return layout, businessError("Unknown layout type " + typeKey)
	}
	err := a.db.Collection("printing_layouts").FindOne(ctx, bson.M{"tid": tid, "type": typeKey, "is_def": true}).Decode(&layout)
	if err == nil {
		return layout, nil
	}
	if !errors.Is(err, mongo.ErrNoDocuments) {
		return layout, err
	}
	// With no default of its own, the type's first built-in the company kept, else its first one of its own,
	// else its first built-in even if removed from the list: a job of a type always has something to print with.
	hidden := a.hiddenLayouts(ctx, tid)
	for _, p := range presetLayouts() {
		if p.Type == typeKey && !slices.Contains(hidden, p.ID) {
			p.Preset = true
			return p, nil
		}
	}
	if e := a.db.Collection("printing_layouts").FindOne(ctx, bson.M{"tid": tid, "type": typeKey}, options.FindOne().SetSort(bson.D{{Key: "name", Value: 1}})).Decode(&layout); e == nil {
		return layout, nil
	}
	for _, p := range presetLayouts() {
		if p.Type == typeKey {
			p.Preset = true
			return p, nil
		}
	}
	return layout, businessError("There is no layout for " + typeKey + " yet; make one in AnnexPrime Printing")
}

// hiddenLayouts are the built-in layouts the company removed from its list.
func (a *App) hiddenLayouts(ctx context.Context, tid string) []string {
	var company Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}, options.FindOne().SetProjection(bson.M{"hid_lay": 1})).Decode(&company); err != nil {
		return nil
	}
	return company.HiddenLayouts
}

// listPrintingLayouts: GET /printing/layouts and /printer/layouts, the presets and the company's own, each type's
// default marked.
func (a *App) listPrintingLayouts(c *gin.Context) {
	ctx := c.Request.Context()
	var own []PrintingLayout
	cur, err := a.db.Collection("printing_layouts").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "type", Value: 1}, {Key: "name", Value: 1}}))
	if err == nil {
		err = cur.All(ctx, &own)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	hasDefault := map[string]bool{}
	for _, l := range own {
		hasDefault[l.Type] = hasDefault[l.Type] || l.IsDefault
	}
	// Built-ins the company removed stay out of the list (?hidden=1 lists them too, marked, to bring back).
	hidden, withHidden := a.hiddenLayouts(ctx, tenant(c)), c.Query("hidden") == "1"
	list := []PrintingLayout{}
	seen := map[string]bool{}
	for _, p := range presetLayouts() {
		gone := slices.Contains(hidden, p.ID)
		if gone && !withHidden {
			continue
		}
		p.Preset, p.Hidden = true, gone
		p.IsDefault = !gone && !hasDefault[p.Type] && !seen[p.Type]
		seen[p.Type] = seen[p.Type] || !gone
		list = append(list, p)
	}
	list = append(list, own...)
	ok(c, 200, fmt.Sprintf("%d layouts", len(list)), list)
}

// restoreLayouts: POST /printing/layouts/restore (and /printer/layouts/restore) {ids} brings back built-in layouts
// the company removed; no ids brings back every one.
func (a *App) restoreLayouts(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	var in struct {
		IDs []string `json:"ids"`
	}
	_ = c.ShouldBindJSON(&in)
	tid, ctx := tenant(c), c.Request.Context()
	update := bson.M{"$unset": bson.M{"hid_lay": ""}}
	if len(in.IDs) > 0 {
		update = bson.M{"$pullAll": bson.M{"hid_lay": in.IDs}}
	}
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, update); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "restored layouts", "printing_layouts", tid, "Built-in layouts back in the list", nil, in.IDs); err != nil {
		log.Printf("printing: audit of restoring layouts failed: %v", err)
	}
	_, _ = a.toPrinter(ctx, tid, "", "layouts", gin.H{"restored": true})
	a.changed(tid, "printing", "")
	ok(c, 200, "Built-in layouts are back", nil)
}

// getPrintingLayout: GET /printer/layouts/:id.
func (a *App) getPrintingLayout(c *gin.Context) {
	layout, err := a.findLayout(c.Request.Context(), tenant(c), c.Param("id"), "")
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, layout.Name, layout)
}

var (
	layoutField  = regexp.MustCompile(`^[A-Za-z_][A-Za-z0-9_.]{0,59}$`)
	elementTypes = []string{"text", "field", "qrcode", "barcode", "table", "line", "box", "image"}
	barcodeTypes = []string{"CODE128", "CODE39", "EAN13", "EAN8", "UPC", "ITF14"}
	papers       = []string{"label", "roll", "sheet"}
)

func clampMm(v, lo, hi float64) float64 { return min(hi, max(lo, v)) }

// cleanLayout checks a layout from the designer and tidies it; the message says what to fix.
func cleanLayout(in PrintingLayout) (PrintingLayout, string) {
	in.Name = strings.Join(strings.Fields(in.Name), " ")
	t, found := layoutTypeOf(in.Type)
	switch {
	case len(in.Name) < 1 || len(in.Name) > 80:
		return in, "Give the layout a name of up to 80 characters"
	case !found:
		return in, "Choose what the layout prints"
	case in.WidthMm < 10 || in.WidthMm > 420:
		return in, "The page must be 10–420 mm wide"
	case in.HeightMm != 0 && (in.HeightMm < 5 || in.HeightMm > 1200):
		return in, "The page must be 5–1200 mm tall, or 0 on a roll (as tall as what it prints)"
	case len(in.Elements) > 200:
		return in, "A layout holds up to 200 elements"
	}
	if !slices.Contains(papers, in.Paper) {
		in.Paper = t.Paper
	}
	for _, m := range []*float64{&in.Margins.Top, &in.Margins.Right, &in.Margins.Bottom, &in.Margins.Left} {
		*m = clampMm(*m, 0, 50)
	}
	height := in.HeightMm
	if height == 0 {
		height = 1200
	}
	for i := range in.Elements {
		e := &in.Elements[i]
		if e.ID = strings.TrimSpace(e.ID); e.ID == "" || len(e.ID) > 40 {
			e.ID = "e" + uuid.NewString()[:8]
		}
		switch {
		case !slices.Contains(elementTypes, e.Type):
			return in, "Element " + e.ID + " has an unknown type"
		case e.Field != "" && !layoutField.MatchString(e.Field):
			return in, "Variable names are letters, numbers and _ (" + e.Field + ")"
		case len(e.Label) > 120 || len(e.Suffix) > 40 || len(e.Value) > 2000:
			return in, "Element " + e.ID + " holds too much text"
		case len(e.Columns) > 12:
			return in, "A table has up to 12 columns"
		}
		e.X, e.Y = clampMm(e.X, -in.WidthMm, in.WidthMm*2), clampMm(e.Y, -height, height*2)
		e.Width, e.Height = clampMm(e.Width, 0, 1000), clampMm(e.Height, 0, 1200)
		if e.FontSize = clampMm(e.FontSize, 0, 96); e.FontSize > 0 && e.FontSize < 4 {
			e.FontSize = 4
		}
		if e.FontWeight != "bold" {
			e.FontWeight = ""
		}
		if e.Align != "center" && e.Align != "right" {
			e.Align = ""
		}
		if !slices.Contains([]int{0, 90, 180, 270}, e.Rotate) {
			e.Rotate = 0
		}
		e.Stroke = clampMm(e.Stroke, 0, 5)
		if e.Type == "barcode" && !slices.Contains(barcodeTypes, e.BarcodeType) {
			e.BarcodeType = "CODE128"
		}
		for j := range e.Columns {
			col := &e.Columns[j]
			if !layoutField.MatchString(col.Field) || len(col.Label) > 40 {
				return in, "Each table column names a variable and a short heading"
			}
			col.Width = clampMm(col.Width, 0, 100)
			if col.Align != "center" && col.Align != "right" {
				col.Align = ""
			}
		}
	}
	return in, ""
}

// savePrintingLayout: POST /printing/layouts (and /printer/layouts) makes a layout, or saves the one its id names;
// PUT /printer/layouts/:id saves that one. A preset is never changed: saving one makes a copy.
func (a *App) savePrintingLayout(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	var in PrintingLayout
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid layout", err)
		return
	}
	if id := c.Param("id"); id != "" {
		in.ID = id
	}
	in, msg := cleanLayout(in)
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	tid, ctx, now := tenant(c), c.Request.Context(), time.Now().UTC()
	layouts := a.db.Collection("printing_layouts")
	var before PrintingLayout
	if in.ID != "" && !strings.HasPrefix(in.ID, "preset-") {
		if err := layouts.FindOne(ctx, bson.M{"_id": in.ID, "tid": tid}).Decode(&before); err != nil && !errors.Is(err, mongo.ErrNoDocuments) {
			dbError(c, err)
			return
		}
	}
	if before.ID == "" {
		in.ID, in.CreatedAt = "layout-"+uuid.NewString()[:12], now
	} else {
		in.CreatedAt = before.CreatedAt
	}
	in.TenantID, in.UpdatedAt, in.UpdatedBy, in.Preset = tid, now, actor(c).Name, false
	err := a.tx(ctx, func(ctx context.Context) error {
		if in.IsDefault {
			if _, e := layouts.UpdateMany(ctx, bson.M{"tid": tid, "type": in.Type, "_id": bson.M{"$ne": in.ID}}, bson.M{"$unset": bson.M{"is_def": ""}}); e != nil {
				return e
			}
		}
		if _, e := layouts.ReplaceOne(ctx, bson.M{"_id": in.ID, "tid": tid}, in, options.Replace().SetUpsert(true)); e != nil {
			return e
		}
		action, old := "made layout", any(nil)
		if before.ID != "" {
			action, old = "changed layout", before
		}
		return a.auditChange(ctx, c, action, "printing_layouts", in.ID, in.Name, old, in)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	_, _ = a.toPrinter(ctx, tid, "", "layouts", gin.H{"id": in.ID})
	ok(c, 200, in.Name+" saved", in)
}

// setDefaultLayout: POST /printer/layouts/:id/default makes it the layout its type prints with; a preset's means
// none of the company's own is.
func (a *App) setDefaultLayout(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	tid, ctx := tenant(c), c.Request.Context()
	layout, err := a.findLayout(ctx, tid, c.Param("id"), "")
	if err != nil {
		operationError(c, err)
		return
	}
	layouts := a.db.Collection("printing_layouts")
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e := layouts.UpdateMany(ctx, bson.M{"tid": tid, "type": layout.Type, "_id": bson.M{"$ne": layout.ID}}, bson.M{"$unset": bson.M{"is_def": ""}}); e != nil {
			return e
		}
		if !layout.Preset {
			if _, e := layouts.UpdateOne(ctx, bson.M{"_id": layout.ID, "tid": tid}, bson.M{"$set": bson.M{"is_def": true}}); e != nil {
				return e
			}
		}
		return a.auditChange(ctx, c, "set default layout", "printing_layouts", layout.ID, layout.Name+" prints "+layout.Type+" jobs that name no layout", nil, nil)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	_, _ = a.toPrinter(ctx, tid, "", "layouts", gin.H{"id": layout.ID})
	ok(c, 200, layout.Name+" is the default", nil)
}

// deletePrintingLayout: DELETE /printing/layouts/:id (and /printer/layouts/:id) removes one of the company's layouts.
func (a *App) deletePrintingLayout(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	id, tid, ctx := c.Param("id"), tenant(c), c.Request.Context()
	if strings.HasPrefix(id, "preset-") {
		// A built-in is never deleted, only taken off the company's list; Restore brings it back.
		var preset PrintingLayout
		for _, p := range presetLayouts() {
			if p.ID == id {
				preset = p
			}
		}
		if preset.ID == "" {
			fail(c, 404, "There is no such built-in layout")
			return
		}
		if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, bson.M{"$addToSet": bson.M{"hid_lay": id}}); err != nil {
			dbError(c, err)
			return
		}
		if err := a.auditChange(ctx, c, "removed layout", "printing_layouts", id, preset.Name+" (built in) removed from the list", nil, nil); err != nil {
			log.Printf("printing: audit of removing layout %s failed: %v", id, err)
		}
		_, _ = a.toPrinter(ctx, tid, "", "layouts", gin.H{"id": id})
		a.changed(tid, "printing", "")
		ok(c, 200, preset.Name+" removed; Restore built-in layouts brings it back", nil)
		return
	}
	var layout PrintingLayout
	if err := a.db.Collection("printing_layouts").FindOneAndDelete(ctx, bson.M{"_id": id, "tid": tid}).Decode(&layout); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "deleted layout", "printing_layouts", id, layout.Name, layout, nil); err != nil {
		log.Printf("printing: audit of deleting layout %s failed: %v", id, err)
	}
	_, _ = a.toPrinter(ctx, tid, "", "layouts", gin.H{"id": id})
	ok(c, 200, layout.Name+" deleted", nil)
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

// getDevicePorts: GET /api/printing/devices/:id/ports returns detected COM ports on the device.
func (a *App) getDevicePorts(c *gin.Context) {
	id, tid, ctx := c.Param("id"), tenant(c), c.Request.Context()
	var dev PrintingDevice
	if err := a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&dev); err != nil {
		fail(c, 404, "Printing device not found")
		return
	}
	ok(c, 200, "Device ports", gin.H{
		"ports":      dev.Ports,
		"portConfig": dev.PortConfig,
		"lastInput":  dev.LastInput,
	})
}

// printerDeviceInput: POST /api/printer/input receives serial device readings from AnnexPrime Printing.
func (a *App) printerDeviceInput(c *gin.Context) {
	dev := printerOf(c)
	var in DeviceInput
	if err := c.ShouldBindJSON(&in); err != nil || in.Port == "" {
		fail(c, 400, "Port and input value required")
		return
	}
	ctx := c.Request.Context()
	in.DeviceID = dev.ID
	in.DeviceName = dev.Name
	in.Timestamp = time.Now().UTC()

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

// printerUpdatePorts: POST /api/printer/ports updates the list of detected serial ports from the desktop app.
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

// sendDeviceInput: POST /api/printing/input lets the web app or tests push simulated or manual scale/scanner data.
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
