package app

import (
	"context"
	"fmt"
	"html/template"
	"math"
	"os"
	"runtime"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
)

// The status page: GET /api/status, open to anyone, says whether the API's services answer and how busy the computer it
// runs on is. A browser gets an HTML page that refreshes itself every 10 seconds; a request that asks for JSON (Accept:
// application/json, or ?format=json) gets the same report as JSON, which AnnexOne Desktop (finding the server) and
// scripts/Production.ps1 read. It answers 200 while MongoDB and Redis do and 503 when either does not; Qdrant only
// speeds search up (MongoDB answers without it), so it never turns the status down.
//
// A report is worked out at most once every 3 seconds and shared, so the page costs nothing however often it is opened,
// and it never touches Redis on the way in (no rate limit), so it still answers when Redis is the thing that is down.

// statusFresh is how long one report is shared.
const statusFresh = 3 * time.Second

// statusCache is the last report and when it was made.
type statusCache struct {
	mu     sync.Mutex
	at     time.Time
	report statusReport
}

// serviceStatus is one service the API needs: up, down, or off (not used here).
type serviceStatus struct {
	Name   string  `json:"name"`
	State  string  `json:"state"`
	Detail string  `json:"detail"`
	Millis float64 `json:"ms"` // how long it took to answer; 0 when off
}

// computerLoad is the whole computer's: CPU busy over a quarter of a second (-1: not known here), memory and the API's
// drive, and on Linux the load averages of 1, 5 and 15 minutes.
type computerLoad struct {
	OS          string    `json:"os"`
	CPUs        int       `json:"cpus"`
	CPUPercent  float64   `json:"cpuPercent"`
	MemoryTotal uint64    `json:"memoryTotal"`
	MemoryUsed  uint64    `json:"memoryUsed"`
	DiskTotal   uint64    `json:"diskTotal"`
	DiskFree    uint64    `json:"diskFree"`
	LoadAverage []float64 `json:"loadAverage,omitempty"`
}

// processLoad is the API's own: its goroutines, the memory Go holds for it, garbage collections and open live streams.
type processLoad struct {
	Go          string `json:"go"`
	Goroutines  int    `json:"goroutines"`
	HeapBytes   uint64 `json:"heapBytes"`
	SystemBytes uint64 `json:"systemBytes"`
	GCRuns      uint32 `json:"gcRuns"`
	LiveStreams int    `json:"liveStreams"`
}

type statusReport struct {
	App      string          `json:"app"`
	Status   string          `json:"status"` // ok, or down when MongoDB or Redis is
	Message  string          `json:"message"`
	Error    string          `json:"error,omitempty"` // the message again when down, as every failing reply has
	Version  string          `json:"version"`
	Mode     string          `json:"mode"` // production or development
	Time     time.Time       `json:"time"`
	Started  time.Time       `json:"started"`
	Uptime   string          `json:"uptime"`
	Services []serviceStatus `json:"services"`
	Computer computerLoad    `json:"computer"`
	Process  processLoad     `json:"process"`
}

// status: GET /api/status.
func (a *App) status(c *gin.Context) {
	report := a.statusNow(c.Request.Context())
	code := 200
	if report.Status != "ok" {
		code = 503
	}
	accept := c.GetHeader("Accept")
	if c.Query("format") == "json" || (strings.Contains(accept, "application/json") && !strings.Contains(accept, "text/html")) {
		c.JSON(code, report)
		return
	}
	// The page has inline styles and nothing else: no scripts, pictures or links out.
	c.Header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
	c.Header("Content-Type", "text/html; charset=utf-8")
	c.Status(code)
	if err := statusPage.Execute(c.Writer, report); err != nil {
		_, _ = fmt.Fprintf(c.Writer, "<p>The status page could not be drawn: %s</p>", template.HTMLEscapeString(err.Error()))
	}
}

// statusNow is the shared report, made afresh when it is older than statusFresh.
func (a *App) statusNow(ctx context.Context) statusReport {
	a.statusLast.mu.Lock()
	defer a.statusLast.mu.Unlock()
	if time.Since(a.statusLast.at) < statusFresh {
		return a.statusLast.report
	}
	// A request that gave up still leaves a whole report for the next one.
	ctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 3*time.Second)
	defer cancel()
	r := a.makeStatus(ctx)
	a.statusLast.at, a.statusLast.report = time.Now(), r
	return r
}

func (a *App) makeStatus(ctx context.Context) statusReport {
	now := time.Now()
	mode := "development"
	if a.cfg.Production {
		mode = "production"
	}
	r := statusReport{App: "AnnexOne", Version: a.cfg.Version, Mode: mode, Time: now, Started: a.started, Uptime: span(now.Sub(a.started))}
	// The services answer while the CPU is measured.
	services := make([]serviceStatus, 4)
	var wg sync.WaitGroup
	wg.Go(func() { services[0] = a.mongoStatus(ctx) })
	wg.Go(func() { services[1] = a.redisStatus(ctx) })
	wg.Go(func() { services[2] = a.qdrantStatus(ctx) })
	wg.Go(func() { services[3] = a.kafkaStatus(ctx) })
	r.Computer = a.computerNow(ctx)
	wg.Wait()
	r.Services = services
	r.Process = a.processNow()
	var down []string
	for _, s := range services[:2] {
		if s.State == "down" {
			down = append(down, s.Name)
		}
	}
	switch len(down) {
	case 0:
		r.Status, r.Message = "ok", "All services are running"
	case 1:
		r.Status, r.Message = "down", down[0]+" is not answering, so the app cannot work"
	default:
		r.Status, r.Message = "down", strings.Join(down, " and ")+" are not answering, so the app cannot work"
	}
	if r.Status != "ok" {
		r.Error = r.Message
	}
	return r
}

// timed runs a service's check and says how long it took.
func timed(name string, check func() (string, error)) serviceStatus {
	start := time.Now()
	detail, err := check()
	ms := math.Round(float64(time.Since(start).Microseconds())/10) / 100
	if err != nil {
		return serviceStatus{Name: name, State: "down", Detail: firstLine(err.Error()), Millis: ms}
	}
	return serviceStatus{Name: name, State: "up", Detail: detail, Millis: ms}
}

func firstLine(s string) string {
	s, _, _ = strings.Cut(s, "\n")
	if len(s) > 160 {
		s = s[:160] + "…"
	}
	return s
}

func (a *App) mongoStatus(ctx context.Context) serviceStatus {
	return timed("MongoDB", func() (string, error) {
		ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
		defer cancel()
		if err := a.mongo.Ping(ctx, nil); err != nil {
			return "", err
		}
		return "Database " + a.cfg.Database, nil
	})
}

func (a *App) redisStatus(ctx context.Context) serviceStatus {
	return timed("Redis", func() (string, error) {
		ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
		defer cancel()
		if err := a.redis.Ping(ctx).Err(); err != nil {
			return "", err
		}
		if a.memory != nil {
			return "Built into the API (USE_REDIS off): sign-ins and codes end when it restarts", nil
		}
		return "Sessions, codes, limits and live updates", nil
	})
}

func (a *App) qdrantStatus(ctx context.Context) serviceStatus {
	if a.index.off {
		return serviceStatus{Name: "Qdrant", State: "off", Detail: "Not used (USE_QDRANT off): search reads MongoDB"}
	}
	return timed("Qdrant", func() (string, error) {
		ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
		defer cancel()
		var info struct {
			Result struct {
				Status string `json:"status"`
				Points int64  `json:"points_count"`
			} `json:"result"`
		}
		if err := a.index.call(ctx, "GET", "", nil, &info); err != nil {
			return "", fmt.Errorf("%v (search reads MongoDB meanwhile)", err)
		}
		return fmt.Sprintf("Search copy %s: %s records", info.Result.Status, groupDigits(info.Result.Points)), nil
	})
}

// computerNow measures the computer: CPU busy over a quarter of a second, memory and the API's drive.
func (a *App) computerNow(ctx context.Context) computerLoad {
	l := computerLoad{OS: runtime.GOOS + "/" + runtime.GOARCH, CPUs: runtime.NumCPU(), CPUPercent: -1, LoadAverage: loadAverage()}
	if idle1, total1, ok := cpuTimes(); ok {
		select {
		case <-ctx.Done():
		case <-time.After(250 * time.Millisecond):
			if idle2, total2, ok := cpuTimes(); ok && total2 > total1 {
				busy := 1 - float64(idle2-idle1)/float64(total2-total1)
				l.CPUPercent = math.Round(math.Max(0, math.Min(1, busy))*1000) / 10
			}
		}
	}
	if total, used, ok := memoryUse(); ok {
		l.MemoryTotal, l.MemoryUsed = total, used
	}
	dir, err := os.Getwd()
	if err != nil {
		dir = "."
	}
	if total, free, ok := diskUse(dir); ok {
		l.DiskTotal, l.DiskFree = total, free
	}
	return l
}

func (a *App) processNow() processLoad {
	var m runtime.MemStats
	runtime.ReadMemStats(&m)
	a.streamMu.Lock()
	streams := 0
	for _, n := range a.streamN {
		streams += n
	}
	a.streamMu.Unlock()
	return processLoad{Go: runtime.Version(), Goroutines: runtime.NumGoroutine(), HeapBytes: m.HeapAlloc, SystemBytes: m.Sys, GCRuns: m.NumGC, LiveStreams: streams}
}

// span is a duration as days, hours and minutes.
func span(d time.Duration) string {
	d = d.Round(time.Minute)
	days, hours, mins := int(d/(24*time.Hour)), int(d%(24*time.Hour)/time.Hour), int(d%time.Hour/time.Minute)
	switch {
	case days > 0:
		return fmt.Sprintf("%dd %dh %dm", days, hours, mins)
	case hours > 0:
		return fmt.Sprintf("%dh %dm", hours, mins)
	}
	return fmt.Sprintf("%dm", mins)
}

// groupDigits writes 1234567 as 12,34,567, as the app does.
func groupDigits(n int64) string {
	s := fmt.Sprint(n)
	if n < 0 || len(s) <= 3 {
		return s
	}
	head, tail := s[:len(s)-3], s[len(s)-3:]
	var parts []string
	for len(head) > 2 {
		parts = append([]string{head[len(head)-2:]}, parts...)
		head = head[:len(head)-2]
	}
	if head != "" {
		parts = append([]string{head}, parts...)
	}
	return strings.Join(append(parts, tail), ",")
}

// bytesText is a size in KB, MB, GB or TB.
func bytesText(n uint64) string {
	const unit = 1024
	if n < unit {
		return fmt.Sprintf("%d B", n)
	}
	v, i := float64(n), -1
	for v >= unit && i < 3 {
		v /= unit
		i++
	}
	return fmt.Sprintf("%.1f %s", v, []string{"KB", "MB", "GB", "TB"}[i])
}

// percentOf is part of whole as a percentage, 0 when whole is.
func percentOf(part, whole uint64) float64 {
	if whole == 0 {
		return 0
	}
	return math.Round(float64(part)/float64(whole)*1000) / 10
}

// meterLevel colours a meter: green to 70 %, amber to 90 %, red above.
func meterLevel(pct float64) string {
	switch {
	case pct >= 90:
		return "bad"
	case pct >= 70:
		return "warn"
	}
	return "good"
}

var statusPage = template.Must(template.New("status").Funcs(template.FuncMap{
	"bytes": bytesText,
	"share": percentOf,
	"level": meterLevel,
	"minus": func(a, b uint64) uint64 { return a - b },
	"clock": func(t time.Time) string { return t.Format("02 Jan 2006, 15:04:05 MST") },
	"pct":   func(v float64) string { return fmt.Sprintf("%.1f %%", v) },
	"load": func(v []float64) string {
		parts := make([]string, len(v))
		for i, x := range v {
			parts[i] = fmt.Sprintf("%.2f", x)
		}
		return strings.Join(parts, " · ")
	},
}).Parse(`<!doctype html>
<html lang="en"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta http-equiv="refresh" content="10">
<meta name="robots" content="noindex">
<title>{{if eq .Status "ok"}}Running{{else}}Down{{end}} · AnnexOne status</title>
<style>
:root{color-scheme:light;--ink:#111;--muted:#666;--line:#e5e5e5;--good:#15803d;--warn:#b45309;--bad:#b91c1c;--off:#737373}
*{box-sizing:border-box}body{margin:0;background:#fafafa;color:var(--ink);font:14px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:880px;margin:0 auto;padding:28px 18px 40px;display:grid;gap:16px}
header{display:flex;flex-wrap:wrap;align-items:center;gap:12px}h1{font-size:20px;margin:0}h2{font-size:15px;margin:0 0 10px}
.pill{display:inline-flex;align-items:center;gap:6px;border-radius:999px;padding:3px 10px;font-weight:600;font-size:13px;background:#fff;border:1px solid var(--line)}
.dot{width:9px;height:9px;border-radius:50%;background:var(--off)}.up .dot,.good .dot{background:var(--good)}.down .dot,.bad .dot{background:var(--bad)}.warn .dot{background:var(--warn)}
.muted{color:var(--muted)}section{background:#fff;border:1px solid var(--line);border-radius:10px;padding:16px}
.grid{display:grid;gap:12px;grid-template-columns:repeat(auto-fit,minmax(190px,1fr))}
.svc{display:grid;grid-template-columns:auto 1fr auto;gap:4px 10px;align-items:center;padding:10px 0;border-top:1px solid var(--line)}.svc:first-of-type{border-top:0;padding-top:0}
.svc b{font-weight:600}.svc .detail{grid-column:2/4;color:var(--muted);font-size:13px;word-break:break-word}
.tile{border:1px solid var(--line);border-radius:8px;padding:12px}.tile .k{color:var(--muted);font-size:12px;text-transform:uppercase;letter-spacing:.04em}.tile .v{font-size:20px;font-weight:600;font-variant-numeric:tabular-nums}
.bar{height:6px;border-radius:3px;background:#eee;overflow:hidden;margin-top:8px}.bar i{display:block;height:100%}.bar .good{background:var(--good)}.bar .warn{background:var(--warn)}.bar .bad{background:var(--bad)}
dl{display:grid;grid-template-columns:auto 1fr;gap:6px 16px;margin:0}dt{color:var(--muted)}dd{margin:0;font-variant-numeric:tabular-nums}
footer{color:var(--muted);font-size:12px}
</style></head><body><main>
<header><h1>AnnexOne status</h1><span class="pill {{if eq .Status "ok"}}up{{else}}down{{end}}"><span class="dot"></span>{{.Message}}</span></header>
<section><h2>Services</h2>
{{range .Services}}<div class="svc {{.State}}"><span class="dot"></span><b>{{.Name}}</b><span class="muted">{{if eq .State "up"}}Running · {{printf "%.1f" .Millis}} ms{{else if eq .State "down"}}Not answering{{else}}Off{{end}}</span><span class="detail">{{.Detail}}</span></div>
{{end}}</section>
{{with .Computer}}<section><h2>Load on this computer</h2><div class="grid">
<div class="tile"><div class="k">CPU</div>{{if ge .CPUPercent 0.0}}<div class="v">{{pct .CPUPercent}}</div><div class="bar"><i class="{{level .CPUPercent}}" style="width:{{.CPUPercent}}%"></i></div>{{else}}<div class="v muted">Not known</div>{{end}}<div class="muted">{{.CPUs}} logical CPUs{{if .LoadAverage}} · load {{load .LoadAverage}}{{end}}</div></div>
{{if .MemoryTotal}}{{$m := share .MemoryUsed .MemoryTotal}}<div class="tile"><div class="k">Memory</div><div class="v">{{pct $m}}</div><div class="bar"><i class="{{level $m}}" style="width:{{$m}}%"></i></div><div class="muted">{{bytes .MemoryUsed}} of {{bytes .MemoryTotal}} in use</div></div>{{end}}
{{if .DiskTotal}}{{$used := minus .DiskTotal .DiskFree}}{{$d := share $used .DiskTotal}}<div class="tile"><div class="k">Disk (the API's drive)</div><div class="v">{{pct $d}}</div><div class="bar"><i class="{{level $d}}" style="width:{{$d}}%"></i></div><div class="muted">{{bytes .DiskFree}} free of {{bytes .DiskTotal}}</div></div>{{end}}
</div></section>{{end}}
<section><h2>The API</h2><dl>
<dt>Version</dt><dd>{{.Version}} ({{.Mode}})</dd>
<dt>Running for</dt><dd>{{.Uptime}}, since {{clock .Started}}</dd>
{{with .Process}}<dt>Memory it holds</dt><dd>{{bytes .HeapBytes}} in use, {{bytes .SystemBytes}} from the system</dd>
<dt>Goroutines</dt><dd>{{.Goroutines}}</dd>
<dt>Live streams open</dt><dd>{{.LiveStreams}}</dd>
<dt>Garbage collections</dt><dd>{{.GCRuns}}</dd>
<dt>Runtime</dt><dd>{{.Go}} on {{$.Computer.OS}}</dd>{{end}}
</dl></section>
<footer>Checked {{clock .Time}} · refreshes every 10 seconds · <a href="?format=json">JSON</a></footer>
</main></body></html>`))
