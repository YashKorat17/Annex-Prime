package app

import (
	"cmp"
	"context"
	"io"
	"net/http"
	"strings"
	"time"

	"annexprime/backend/internal/docdb"
	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// All statistics, forecasting, pattern learning, and AI computations live in the Rust Axum service (stats/).
// Caddy and Vite route GET /api/ai* directly to STATS_API_URL; proxyStatsAI delegates any direct hits.

var statsHTTP = &http.Client{
	Timeout: 120 * time.Second,
	Transport: &http.Transport{
		MaxIdleConns:        128,
		MaxIdleConnsPerHost: 128,
		IdleConnTimeout:     90 * time.Second,
	},
}

func (a *App) statsURL(path string) string {
	base := cmp.Or(a.cfg.StatsAPIURL, "http://127.0.0.1:8081")
	return base + path
}

func (a *App) statsDB() *docdb.Database {
	name := cmp.Or(a.cfg.StatsDatabase, "statistics")
	return a.scylla.Database(name)
}

func (a *App) ensureStatsIndexes(ctx context.Context) error {
	db := a.statsDB()
	if _, err := db.Collection("ai_patterns").Indexes().CreateOne(ctx, docdb.IndexModel{
		Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}},
	}); err != nil {
		return err
	}
	_, err := db.Collection("ai_pattern_checks").Indexes().CreateOne(ctx, docdb.IndexModel{
		Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "day", Value: 1}},
	})
	return err
}

func (a *App) ensureForecastIndexes(ctx context.Context) error {
	_, err := a.statsDB().Collection("fc_predictions").Indexes().CreateMany(ctx, []docdb.IndexModel{
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "st", Value: 1}, {Key: "to", Value: 1}}},
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "st", Value: 1}, {Key: "e_at", Value: -1}}},
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "st", Value: 1}, {Key: "hit", Value: 1}}},
	})
	return err
}

// proxyStatsAI forwards an incoming GET /api/ai* request directly to the Rust Axum stats service.
func (a *App) proxyStatsAI(c *gin.Context, path string) {
	target := a.statsURL(path)
	if c.Request.URL.RawQuery != "" {
		target += "?" + c.Request.URL.RawQuery
	}
	req, err := http.NewRequestWithContext(c.Request.Context(), http.MethodGet, target, nil)
	if err != nil {
		fail(c, 500, "Something went wrong")
		return
	}
	for _, h := range []string{"Cookie", "Authorization", "X-Firm", "X-Forwarded-For"} {
		if v := c.GetHeader(h); v != "" {
			req.Header.Set(h, v)
		}
	}
	resp, err := statsHTTP.Do(req)
	if err != nil {
		dbError(c, err)
		return
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(resp.Body)
	if err != nil {
		dbError(c, err)
		return
	}
	ct := cmp.Or(resp.Header.Get("Content-Type"), "application/json; charset=utf-8")
	c.Data(resp.StatusCode, ct, body)
}

func (a *App) aiInsights(c *gin.Context)          { a.proxyStatsAI(c, "/api/ai") }
func (a *App) aiReorder(c *gin.Context)           { a.proxyStatsAI(c, "/api/ai/reorder") }
func (a *App) aiStatistics(c *gin.Context)        { a.proxyStatsAI(c, "/api/ai/statistics") }
func (a *App) aiStatisticsSummary(c *gin.Context) { a.proxyStatsAI(c, "/api/ai/statistics/summary") }
func (a *App) aiForecast(c *gin.Context)          { a.proxyStatsAI(c, "/api/ai/forecast") }
func (a *App) aiModels(c *gin.Context)            { a.proxyStatsAI(c, "/api/ai/models") }
func (a *App) aiWorks(c *gin.Context)             { a.proxyStatsAI(c, "/api/ai/works") }

// shouldRouteToRust matches every API route served by the Rust Axum service (stats/).
// Caddy routes these directly to stats:8081; this fallback covers direct :8080 hits.
func shouldRouteToRust(p string) bool {
	if p == "/api/melting" || strings.HasPrefix(p, "/api/melting/") ||
		p == "/api/storage" || strings.HasPrefix(p, "/api/storage/") ||
		strings.HasPrefix(p, "/api/public/storage/") ||
		p == "/api/planner" || strings.HasPrefix(p, "/api/planner/") ||
		p == "/api/reminders" || strings.HasPrefix(p, "/api/reminders/") ||
		p == "/api/records/works" || p == "/api/records/employees" {
		return true
	}
	if rest, ok := strings.CutPrefix(p, "/api/records/works/"); ok {
		return rest != "" && !strings.ContainsRune(rest, '/')
	}
	if rest, ok := strings.CutPrefix(p, "/api/records/employees/"); ok {
		if rest == "" {
			return false
		}
		if !strings.ContainsRune(rest, '/') {
			return true
		}
		id, tail, ok := strings.Cut(rest, "/")
		return ok && id != "" && tail == "costs"
	}
	return false
}

func (a *App) routeToRust(c *gin.Context) {
	if shouldRouteToRust(c.Request.URL.Path) {
		a.proxyToStats(c)
		c.Abort()
		return
	}
	c.Next()
}

// proxyToStats streams any request directly to the Rust Axum service (used as fallback when Caddy is bypassed).
func (a *App) proxyToStats(c *gin.Context) {
	target := a.statsURL(c.Request.URL.RequestURI())
	req, err := http.NewRequestWithContext(c.Request.Context(), c.Request.Method, target, c.Request.Body)
	if err != nil {
		fail(c, 500, "Something went wrong")
		return
	}
	req.ContentLength = c.Request.ContentLength
	for _, h := range []string{"Cookie", "Authorization", "X-Firm", "X-CSRF-Token", "X-Tab", "X-Forwarded-For", "Content-Type", "Range", "Accept"} {
		if v := c.GetHeader(h); v != "" {
			req.Header.Set(h, v)
		}
	}
	resp, err := statsHTTP.Do(req)
	if err != nil {
		dbError(c, err)
		return
	}
	defer resp.Body.Close()
	for _, h := range []string{"Content-Type", "Content-Disposition", "Content-Range", "Accept-Ranges", "Cache-Control", "X-App-Version"} {
		if v := resp.Header.Get(h); v != "" {
			c.Header(h, v)
		}
	}
	if resp.ContentLength >= 0 {
		c.DataFromReader(resp.StatusCode, resp.ContentLength, cmp.Or(resp.Header.Get("Content-Type"), "application/json; charset=utf-8"), resp.Body, nil)
		return
	}
	c.Status(resp.StatusCode)
	_, _ = io.Copy(c.Writer, resp.Body)
}
