package app

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// PrintingDevice represents a physical computer or workstation running the AnnexPrime Printing application.
type PrintingDevice struct {
	ID             string        `bson:"_id,omitempty" json:"id"`
	TenantID       string        `bson:"tid,omitempty" json:"tenantId,omitempty"`
	Name           string        `bson:"name,omitempty" json:"name"`
	Hostname       string        `bson:"hostname,omitempty" json:"hostname"`
	OS             string        `bson:"os,omitempty" json:"os"`
	IP             string        `bson:"ip,omitempty" json:"ip"`
	Version        string        `bson:"ver,omitempty" json:"version"`
	Printers       []PrinterInfo `bson:"printers,omitempty" json:"printers"`
	DefaultPrinter string        `bson:"def_printer,omitempty" json:"defaultPrinter"`
	IsDefault      bool          `bson:"is_def,omitempty" json:"isDefault"`
	Online         bool          `bson:"-" json:"online"`
	LastSeen       time.Time     `bson:"seen,omitempty" json:"lastSeen"`
	CreatedAt      time.Time     `bson:"c_at,omitempty" json:"createdAt"`
}

// PrinterInfo represents an installed hardware printer on a PrintingDevice.
type PrinterInfo struct {
	Name      string `bson:"name" json:"name"`
	IsDefault bool   `bson:"is_def" json:"isDefault"`
	Status    string `bson:"status,omitempty" json:"status"`
	Kind      string `bson:"kind,omitempty" json:"kind"` // label, receipt, laser, raw
}

// PrintJob is a print job sent to a PrintingDevice via SSE.
type PrintJob struct {
	ID          string          `bson:"_id,omitempty" json:"id"`
	TenantID    string          `bson:"tid,omitempty" json:"tenantId,omitempty"`
	DeviceID    string          `bson:"dev_id,omitempty" json:"deviceId"`
	DeviceName  string          `bson:"dev_name,omitempty" json:"deviceName,omitempty"`
	PrinterName string          `bson:"printer,omitempty" json:"printerName"`
	Type        string          `bson:"type,omitempty" json:"type"` // receipt, label, invoice, html, raw, template
	Title       string          `bson:"title,omitempty" json:"title"`
	AutoPrint   bool            `bson:"auto,omitempty" json:"autoPrint"`
	Copies      int             `bson:"copies,omitempty" json:"copies"`
	Page        PrintPageConfig `bson:"page,omitempty" json:"page"`
	Data        any             `bson:"data,omitempty" json:"data,omitempty"`
	HTML        string          `bson:"html,omitempty" json:"html,omitempty"`
	Raw         string          `bson:"raw,omitempty" json:"raw,omitempty"`
	TemplateID  string          `bson:"tpl_id,omitempty" json:"templateId,omitempty"`
	Status      string          `bson:"status,omitempty" json:"status"` // queued, sent, printing, completed, failed
	Error       string          `bson:"err,omitempty" json:"error,omitempty"`
	CreatedAt   time.Time       `bson:"c_at,omitempty" json:"createdAt"`
	CreatedBy   string          `bson:"by,omitempty" json:"createdBy"`
}

// PrintPageConfig defines paper and dimensions for a print job.
type PrintPageConfig struct {
	Size        string        `bson:"size,omitempty" json:"size"` // Receipt80, Receipt58, Tag50x25, A4, A5, Custom
	Width       float64       `bson:"w,omitempty" json:"width"`
	Height      float64       `bson:"h,omitempty" json:"height"`
	Unit        string        `bson:"u,omitempty" json:"unit"` // mm, in, pt
	Orientation string        `bson:"ori,omitempty" json:"orientation"`
	Margins     MarginsConfig `bson:"mrg,omitempty" json:"margins"`
}

// MarginsConfig defines page margins in mm.
type MarginsConfig struct {
	Top    float64 `bson:"t" json:"top"`
	Right  float64 `bson:"r" json:"right"`
	Bottom float64 `bson:"b" json:"bottom"`
	Left   float64 `bson:"l" json:"left"`
}

// PrintingLayout is a saved drag-and-drop template layout for printing labels, receipts, or invoices.
type PrintingLayout struct {
	ID          string          `bson:"_id,omitempty" json:"id"`
	TenantID    string          `bson:"tid,omitempty" json:"tenantId,omitempty"`
	Name        string          `bson:"name,omitempty" json:"name"`
	Type        string          `bson:"type,omitempty" json:"type"` // label, receipt, invoice
	WidthMm     float64         `bson:"w_mm,omitempty" json:"widthMm"`
	HeightMm    float64         `bson:"h_mm,omitempty" json:"heightMm"`
	Margins     MarginsConfig   `bson:"mrg,omitempty" json:"margins"`
	IsDefault   bool            `bson:"is_def,omitempty" json:"isDefault"`
	Elements    []LayoutElement `bson:"elements,omitempty" json:"elements"`
	CreatedAt   time.Time       `bson:"c_at,omitempty" json:"createdAt"`
	UpdatedAt   time.Time       `bson:"u_at,omitempty" json:"updatedAt"`
}

// LayoutElement is a draggable element on a printing layout canvas.
type LayoutElement struct {
	ID          string  `bson:"id" json:"id"`
	Type        string  `bson:"type" json:"type"` // text, field, barcode, qrcode, line, image
	Field       string  `bson:"field,omitempty" json:"field,omitempty"`
	Label       string  `bson:"label,omitempty" json:"label,omitempty"`
	Value       string  `bson:"val,omitempty" json:"value,omitempty"`
	X           float64 `bson:"x" json:"x"` // mm
	Y           float64 `bson:"y" json:"y"` // mm
	Width       float64 `bson:"w" json:"width"` // mm
	Height      float64 `bson:"h" json:"height"` // mm
	FontSize    float64 `bson:"font_size,omitempty" json:"fontSize,omitempty"`
	FontWeight  string  `bson:"weight,omitempty" json:"fontWeight,omitempty"` // normal, bold
	Align       string  `bson:"align,omitempty" json:"align,omitempty"` // left, center, right
	BarcodeType string  `bson:"barcode_type,omitempty" json:"barcodeType,omitempty"` // CODE128, QR
}

func (a *App) printDeviceKey(tid, deviceId string) string {
	return "annexprime:" + a.cfg.Database + ":print:device:" + tid + ":" + deviceId
}

func (a *App) printDefaultKey(tid string) string {
	return "annexprime:" + a.cfg.Database + ":print:default:" + tid
}

func (a *App) printChannel(tid, deviceId string) string {
	return "annexprime:" + a.cfg.Database + ":print:chan:" + tid + ":" + deviceId
}

func (a *App) printBroadcastChannel(tid string) string {
	return "annexprime:" + a.cfg.Database + ":print:chan:" + tid + ":broadcast"
}

// printingStream handles the persistent Server-Sent Events (SSE) connection from the AnnexPrime Printing application.
func (a *App) printingStream(c *gin.Context) {
	tid := tenant(c)
	deviceId := strings.TrimSpace(c.Query("device"))
	if deviceId == "" {
		fail(c, 400, "Device ID is required in ?device=")
		return
	}

	deviceName := c.Query("name")
	if deviceName == "" {
		deviceName = "Printing Device " + deviceId[:min(6, len(deviceId))]
	}

	ctx := c.Request.Context()
	onlineKey := a.printDeviceKey(tid, deviceId)

	// Set online status in Redis with a 45 second TTL
	_ = a.redis.Set(ctx, onlineKey, "online", 45*time.Second).Err()

	// Update last seen in MongoDB
	_, _ = a.db.Collection("printing_devices").UpdateOne(ctx,
		bson.M{"_id": deviceId, "tid": tid},
		bson.M{
			"$set": bson.M{
				"seen": time.Now().UTC(),
				"ip":   c.ClientIP(),
			},
			"$setOnInsert": bson.M{
				"name": deviceName,
				"c_at": time.Now().UTC(),
			},
		},
		options.UpdateOne().SetUpsert(true),
	)

	// Notify web frontend that device came online
	a.changed(tid, "printing", "")

	c.Header("Content-Type", "text/event-stream")
	c.Header("Cache-Control", "no-cache")
	c.Header("Connection", "keep-alive")
	c.Header("X-Accel-Buffering", "no")
	c.Status(http.StatusOK)

	_, _ = c.Writer.WriteString(": connected\n\n")
	c.Writer.Flush()

	// Subscribe to device-specific channel and company broadcast channel
	chanDevice := a.printChannel(tid, deviceId)
	chanBroadcast := a.printBroadcastChannel(tid)

	msgDev, leaveDev, err1 := a.live.join(ctx, chanDevice)
	if err1 != nil {
		log.Printf("SSE join device channel failed: %v", err1)
		return
	}
	defer leaveDev()

	msgBrd, leaveBrd, err2 := a.live.join(ctx, chanBroadcast)
	if err2 != nil {
		log.Printf("SSE join broadcast channel failed: %v", err2)
		return
	}
	defer leaveBrd()

	ticker := time.NewTicker(15 * time.Second)
	defer ticker.Stop()

	defer func() {
		_ = a.redis.Del(context.Background(), onlineKey).Err()
		a.changed(tid, "printing", "")
	}()

	for {
		select {
		case <-ctx.Done():
			return

		case payload := <-msgDev:
			_, _ = fmt.Fprintf(c.Writer, "event: print_job\ndata: %s\n\n", payload)
			c.Writer.Flush()

		case payload := <-msgBrd:
			_, _ = fmt.Fprintf(c.Writer, "event: print_job\ndata: %s\n\n", payload)
			c.Writer.Flush()

		case <-ticker.C:
			// Ping and renew Redis online TTL
			_ = a.redis.Set(context.Background(), onlineKey, "online", 45*time.Second).Err()
			_, _ = c.Writer.WriteString(": ping\n\n")
			c.Writer.Flush()
		}
	}
}

// registerPrintingDevice registers or updates a desktop printing device and its connected physical printers.
func (a *App) registerPrintingDevice(c *gin.Context) {
	tid := tenant(c)
	var in PrintingDevice
	if err := c.ShouldBindJSON(&in); err != nil || in.ID == "" {
		fail(c, 400, "Device ID and details required")
		return
	}

	ctx := c.Request.Context()
	in.TenantID = tid
	in.LastSeen = time.Now().UTC()
	in.IP = c.ClientIP()

	// If no default printer specified, take the first one marked default or first printer
	if in.DefaultPrinter == "" && len(in.Printers) > 0 {
		for _, p := range in.Printers {
			if p.IsDefault {
				in.DefaultPrinter = p.Name
				break
			}
		}
		if in.DefaultPrinter == "" {
			in.DefaultPrinter = in.Printers[0].Name
		}
	}

	// Check if this is the first device for the tenant; if so, make it default
	count, _ := a.db.Collection("printing_devices").CountDocuments(ctx, bson.M{"tid": tid})
	if count == 0 {
		in.IsDefault = true
		_ = a.redis.Set(ctx, a.printDefaultKey(tid), in.ID, 0).Err()
	}

	_, err := a.db.Collection("printing_devices").UpdateOne(ctx,
		bson.M{"_id": in.ID, "tid": tid},
		bson.M{
			"$set": bson.M{
				"name":        in.Name,
				"hostname":    in.Hostname,
				"os":          in.OS,
				"ip":          in.IP,
				"ver":         in.Version,
				"printers":    in.Printers,
				"def_printer": in.DefaultPrinter,
				"seen":        in.LastSeen,
			},
			"$setOnInsert": bson.M{
				"c_at":   time.Now().UTC(),
				"is_def": in.IsDefault,
			},
		},
		options.UpdateOne().SetUpsert(true),
	)
	if err != nil {
		fail(c, 500, "Could not register printing device")
		return
	}

	// Set online in Redis
	_ = a.redis.Set(ctx, a.printDeviceKey(tid, in.ID), "online", 45*time.Second).Err()
	a.changed(tid, "printing", "")

	in.Online = true
	ok(c, 200, "Printing device registered", in)
}

// printingHeartbeat updates device online status and optional hardware printer list.
func (a *App) printingHeartbeat(c *gin.Context) {
	tid := tenant(c)
	var in struct {
		ID             string        `json:"id"`
		Printers       []PrinterInfo `json:"printers,omitempty"`
		DefaultPrinter string        `json:"defaultPrinter,omitempty"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || in.ID == "" {
		fail(c, 400, "Device ID required")
		return
	}

	ctx := c.Request.Context()
	_ = a.redis.Set(ctx, a.printDeviceKey(tid, in.ID), "online", 45*time.Second).Err()

	up := bson.M{"seen": time.Now().UTC(), "ip": c.ClientIP()}
	if len(in.Printers) > 0 {
		up["printers"] = in.Printers
	}
	if in.DefaultPrinter != "" {
		up["def_printer"] = in.DefaultPrinter
	}
	_, _ = a.db.Collection("printing_devices").UpdateOne(ctx, bson.M{"_id": in.ID, "tid": tid}, bson.M{"$set": up})

	ok(c, 200, "Heartbeat acknowledged", nil)
}

// listPrintingDevices returns all registered printing devices and their real-time online status.
func (a *App) listPrintingDevices(c *gin.Context) {
	tid := tenant(c)
	ctx := c.Request.Context()

	cur, err := a.db.Collection("printing_devices").Find(ctx, bson.M{"tid": tid})
	if err != nil {
		fail(c, 500, "Could not load printing devices")
		return
	}
	defer cur.Close(ctx)

	var list []PrintingDevice
	if err := cur.All(ctx, &list); err != nil {
		fail(c, 500, "Could not decode printing devices")
		return
	}

	defDevID, _ := a.redis.Get(ctx, a.printDefaultKey(tid)).Result()

	for i := range list {
		// Check Redis online key
		exists, _ := a.redis.Exists(ctx, a.printDeviceKey(tid, list[i].ID)).Result()
		list[i].Online = exists > 0

		if defDevID != "" {
			list[i].IsDefault = (list[i].ID == defDevID)
		}
	}

	ok(c, 200, fmt.Sprintf("%d device(s)", len(list)), list)
}

// setDefaultPrintingDevice sets the default printing device and default printer for this company.
func (a *App) setDefaultPrintingDevice(c *gin.Context) {
	tid := tenant(c)
	id := c.Param("id")
	if id == "" {
		fail(c, 400, "Device ID required")
		return
	}

	var in struct {
		DefaultPrinter string `json:"defaultPrinter"`
	}
	_ = c.ShouldBindJSON(&in)

	ctx := c.Request.Context()

	// Update Redis default key
	_ = a.redis.Set(ctx, a.printDefaultKey(tid), id, 0).Err()

	// Update MongoDB
	_, _ = a.db.Collection("printing_devices").UpdateMany(ctx, bson.M{"tid": tid}, bson.M{"$set": bson.M{"is_def": false}})
	up := bson.M{"is_def": true}
	if in.DefaultPrinter != "" {
		up["def_printer"] = in.DefaultPrinter
	}
	_, err := a.db.Collection("printing_devices").UpdateOne(ctx, bson.M{"_id": id, "tid": tid}, bson.M{"$set": up})
	if err != nil {
		fail(c, 500, "Could not update default device")
		return
	}

	a.changed(tid, "printing", "")
	ok(c, 200, "Default printing device updated", nil)
}

// deletePrintingDevice removes a printing device.
func (a *App) deletePrintingDevice(c *gin.Context) {
	tid := tenant(c)
	id := c.Param("id")
	if id == "" {
		fail(c, 400, "Device ID required")
		return
	}

	ctx := c.Request.Context()
	_, _ = a.db.Collection("printing_devices").DeleteOne(ctx, bson.M{"_id": id, "tid": tid})
	_ = a.redis.Del(ctx, a.printDeviceKey(tid, id)).Err()

	defID, _ := a.redis.Get(ctx, a.printDefaultKey(tid)).Result()
	if defID == id {
		_ = a.redis.Del(ctx, a.printDefaultKey(tid)).Err()
	}

	a.changed(tid, "printing", "")
	ok(c, 200, "Printing device removed", nil)
}

// submitPrintJob triggers an immediate print job (One-Click Print) to the target or default online device.
func (a *App) submitPrintJob(c *gin.Context) {
	tid := tenant(c)
	var in PrintJob
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Invalid print job payload")
		return
	}

	ctx := c.Request.Context()

	// Resolve target device
	var targetDev PrintingDevice
	if in.DeviceID != "" {
		if err := a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": in.DeviceID, "tid": tid}).Decode(&targetDev); err != nil {
			fail(c, 404, "Target printing device not found")
			return
		}
	} else {
		// Try default device from Redis
		defID, _ := a.redis.Get(ctx, a.printDefaultKey(tid)).Result()
		if defID != "" {
			_ = a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": defID, "tid": tid}).Decode(&targetDev)
		}

		// If not found or offline, find any online device
		if targetDev.ID == "" {
			cur, err := a.db.Collection("printing_devices").Find(ctx, bson.M{"tid": tid})
			if err == nil {
				var all []PrintingDevice
				_ = cur.All(ctx, &all)
				for _, d := range all {
					if n, _ := a.redis.Exists(ctx, a.printDeviceKey(tid, d.ID)).Result(); n > 0 {
						targetDev = d
						break
					}
				}
				if targetDev.ID == "" && len(all) > 0 {
					targetDev = all[0]
				}
			}
		}
	}

	if targetDev.ID == "" {
		fail(c, 400, "No printing device is configured. Set up AnnexPrime Printing in Settings → Printing.")
		return
	}

	in.DeviceID = targetDev.ID
	in.DeviceName = targetDev.Name

	if in.PrinterName == "" {
		in.PrinterName = targetDev.DefaultPrinter
		if in.PrinterName == "" && len(targetDev.Printers) > 0 {
			in.PrinterName = targetDev.Printers[0].Name
		}
	}

	if in.Copies <= 0 {
		in.Copies = 1
	}

	in.ID = "JOB-" + strings.ToUpper(uuid.NewString()[:8])
	in.TenantID = tid
	in.CreatedAt = time.Now().UTC()
	in.CreatedBy = actor(c).Name
	in.Status = "sent"

	// Save to MongoDB history
	_, _ = a.db.Collection("printing_jobs").InsertOne(ctx, in)

	// Publish to Redis channel for the device
	payload, err := json.Marshal(in)
	if err != nil {
		fail(c, 500, "Could not encode print job")
		return
	}

	chanDevice := a.printChannel(tid, in.DeviceID)
	recipients, err := a.redis.Publish(ctx, chanDevice, string(payload)).Result()
	if err != nil {
		log.Printf("Print job publish failed: %v", err)
		fail(c, 503, "Print message broker error")
		return
	}

	msg := fmt.Sprintf("Print job %s sent to %s on %s", in.ID, in.PrinterName, in.DeviceName)
	if recipients == 0 {
		msg += " (Device is currently queued/offline and will print upon reconnection)"
	}

	ok(c, 200, msg, in)
}

// updateJobStatus updates the status of a print job (reported back by the desktop app).
func (a *App) updateJobStatus(c *gin.Context) {
	tid := tenant(c)
	id := c.Param("id")
	var in struct {
		Status string `json:"status"` // completed, failed, printing
		Error  string `json:"error,omitempty"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || id == "" {
		fail(c, 400, "Status required")
		return
	}

	ctx := c.Request.Context()
	_, _ = a.db.Collection("printing_jobs").UpdateOne(ctx,
		bson.M{"_id": id, "tid": tid},
		bson.M{"$set": bson.M{"status": in.Status, "err": in.Error}},
	)

	a.changed(tid, "printing", "")
	ok(c, 200, "Job status updated", nil)
}

// listPrintJobs returns recent print jobs for this business.
func (a *App) listPrintJobs(c *gin.Context) {
	tid := tenant(c)
	ctx := c.Request.Context()

	opts := options.Find().SetSort(bson.M{"c_at": -1}).SetLimit(50)
	cur, err := a.db.Collection("printing_jobs").Find(ctx, bson.M{"tid": tid}, opts)
	if err != nil {
		fail(c, 500, "Could not load print jobs")
		return
	}
	defer cur.Close(ctx)

	var list []PrintJob
	if err := cur.All(ctx, &list); err != nil {
		fail(c, 500, "Could not decode print jobs")
		return
	}

	ok(c, 200, fmt.Sprintf("%d job(s)", len(list)), list)
}

// listPrintingLayouts returns predefined presets and custom saved layouts.
func (a *App) listPrintingLayouts(c *gin.Context) {
	tid := tenant(c)
	ctx := c.Request.Context()

	// Builtin presets
	presets := []PrintingLayout{
		{
			ID:       "preset-tag-50x25",
			TenantID: tid,
			Name:     "Jewellery Tag 50 × 25 mm",
			Type:     "label",
			WidthMm:  50,
			HeightMm: 25,
			Margins:  MarginsConfig{Top: 1, Right: 1, Bottom: 1, Left: 1},
			Elements: []LayoutElement{
				{ID: "e1", Type: "barcode", Field: "barcode", Label: "Barcode", X: 2, Y: 2, Width: 22, Height: 9, BarcodeType: "CODE128"},
				{ID: "e2", Type: "text", Field: "item_name", Label: "Item Name", Value: "Gold Ring", X: 2, Y: 12, Width: 22, Height: 4, FontSize: 8, FontWeight: "bold"},
				{ID: "e3", Type: "field", Field: "gross_weight", Label: "Gross", Value: "4.850 g", X: 26, Y: 2, Width: 22, Height: 4, FontSize: 8},
				{ID: "e4", Type: "field", Field: "net_weight", Label: "Net", Value: "4.740 g", X: 26, Y: 7, Width: 22, Height: 4, FontSize: 8, FontWeight: "bold"},
				{ID: "e5", Type: "field", Field: "purity", Label: "Touch", Value: "91.6 %", X: 26, Y: 12, Width: 22, Height: 4, FontSize: 8},
				{ID: "e6", Type: "qrcode", Field: "qr_code", Label: "QR", X: 26, Y: 17, Width: 7, Height: 7},
			},
		},
		{
			ID:       "preset-receipt-80",
			TenantID: tid,
			Name:     "Thermal Receipt 80 mm",
			Type:     "receipt",
			WidthMm:  80,
			HeightMm: 0, // continuous roll
			Margins:  MarginsConfig{Top: 2, Right: 2, Bottom: 2, Left: 2},
			Elements: []LayoutElement{
				{ID: "r1", Type: "text", Field: "shop_title", Label: "Shop Name", Value: "ANNEX JEWELLERS", X: 5, Y: 2, Width: 70, Height: 6, FontSize: 12, FontWeight: "bold", Align: "center"},
				{ID: "r2", Type: "text", Field: "header_meta", Label: "Address & GSTIN", Value: "Main Road, Jewellery Market\nGSTIN: 24AAAAA0000A1Z5", X: 5, Y: 9, Width: 70, Height: 8, FontSize: 8, Align: "center"},
				{ID: "r3", Type: "line", X: 2, Y: 18, Width: 76, Height: 1},
				{ID: "r4", Type: "field", Field: "invoice_no", Label: "Bill No", Value: "INV-2026-0042", X: 2, Y: 20, Width: 35, Height: 4, FontSize: 8},
				{ID: "r5", Type: "field", Field: "date", Label: "Date", Value: "14 Nov 2026", X: 40, Y: 20, Width: 38, Height: 4, FontSize: 8, Align: "right"},
				{ID: "r6", Type: "field", Field: "customer_name", Label: "Customer", Value: "Walk-in Customer", X: 2, Y: 25, Width: 76, Height: 4, FontSize: 8},
				{ID: "r7", Type: "line", X: 2, Y: 30, Width: 76, Height: 1},
				{ID: "r8", Type: "field", Field: "items_table", Label: "Items Table", X: 2, Y: 32, Width: 76, Height: 20, FontSize: 8},
				{ID: "r9", Type: "field", Field: "total_amount", Label: "Total", Value: "₹ 48,500.00", X: 20, Y: 54, Width: 58, Height: 6, FontSize: 11, FontWeight: "bold", Align: "right"},
				{ID: "r10", Type: "qrcode", Field: "upi_qr", Label: "UPI QR", X: 30, Y: 62, Width: 20, Height: 20},
				{ID: "r11", Type: "text", Field: "footer", Label: "Footer Note", Value: "Thank you! Visit again.", X: 5, Y: 84, Width: 70, Height: 4, FontSize: 8, Align: "center"},
			},
		},
		{
			ID:       "preset-receipt-58",
			TenantID: tid,
			Name:     "Thermal Receipt 58 mm",
			Type:     "receipt",
			WidthMm:  58,
			HeightMm: 0,
			Margins:  MarginsConfig{Top: 2, Right: 2, Bottom: 2, Left: 2},
			Elements: []LayoutElement{
				{ID: "c1", Type: "text", Field: "shop_title", Label: "Shop Name", Value: "ANNEX PRIME", X: 2, Y: 2, Width: 54, Height: 5, FontSize: 10, FontWeight: "bold", Align: "center"},
				{ID: "c2", Type: "field", Field: "invoice_no", Label: "Bill No", Value: "RET-0012", X: 2, Y: 8, Width: 26, Height: 4, FontSize: 7},
				{ID: "c3", Type: "field", Field: "total_amount", Label: "Total", Value: "₹ 1,250", X: 28, Y: 8, Width: 28, Height: 4, FontSize: 8, FontWeight: "bold", Align: "right"},
			},
		},
	}

	cur, err := a.db.Collection("printing_layouts").Find(ctx, bson.M{"tid": tid})
	if err == nil {
		var customs []PrintingLayout
		_ = cur.All(ctx, &customs)
		presets = append(presets, customs...)
	}

	ok(c, 200, fmt.Sprintf("%d layouts", len(presets)), presets)
}

// savePrintingLayout creates or updates a custom printing layout.
func (a *App) savePrintingLayout(c *gin.Context) {
	tid := tenant(c)
	var in PrintingLayout
	if err := c.ShouldBindJSON(&in); err != nil || in.Name == "" {
		fail(c, 400, "Layout name required")
		return
	}

	ctx := c.Request.Context()
	if in.ID == "" {
		in.ID = "layout-" + uuid.NewString()[:8]
		in.CreatedAt = time.Now().UTC()
	}
	in.TenantID = tid
	in.UpdatedAt = time.Now().UTC()

	_, err := a.db.Collection("printing_layouts").UpdateOne(ctx,
		bson.M{"_id": in.ID, "tid": tid},
		bson.M{"$set": in},
		options.UpdateOne().SetUpsert(true),
	)
	if err != nil {
		fail(c, 500, "Could not save layout")
		return
	}

	a.changed(tid, "printing", "")
	ok(c, 200, "Layout saved", in)
}

// deletePrintingLayout removes a custom printing layout.
func (a *App) deletePrintingLayout(c *gin.Context) {
	tid := tenant(c)
	id := c.Param("id")
	if id == "" {
		fail(c, 400, "Layout ID required")
		return
	}

	ctx := c.Request.Context()
	_, _ = a.db.Collection("printing_layouts").DeleteOne(ctx, bson.M{"_id": id, "tid": tid})

	a.changed(tid, "printing", "")
	ok(c, 200, "Layout deleted", nil)
}
