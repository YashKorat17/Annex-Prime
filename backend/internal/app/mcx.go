package app

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"net/http"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/sync/errgroup"
)

// MCX Silver and Gold futures expiries and nearest-expiry live quotes from Moneycontrol.
// Market expiry dates are global (the same for every company), so mcx_expiries stores one document per
// commodity ("SILVER", "GOLD") rather than duplicating them per company. When all stored expiries pass
// today in IST, or Moneycontrol rolls over a contract, the server re-fetches fresh dates automatically.

const mcxUserAgent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

var (
	mcxHTTP       = &http.Client{Timeout: 10 * time.Second}
	mcxSelectRe   = regexp.MustCompile(`(?is)<select[\s\S]*?</select>`)
	mcxOptionRe   = regexp.MustCompile(`(?i)<option[^>]*value=["'](\d{4}-\d{2}-\d{2})["'][^>]*>`)
	mcxPageURLMap = map[string]string{
		"SILVER": "https://www.moneycontrol.com/commodity/mcx-silver-price/?type=futures",
		"GOLD":   "https://www.moneycontrol.com/commodity/mcx-gold-price/?type=futures",
	}
)

type mcxExpiryDoc struct {
	ID        string    `bson:"_id"`
	Expiries  []string  `bson:"expiries"`
	FetchedAt time.Time `bson:"fetched_at"`
}

// MCXExpiryItem is one active expiry date returned by /api/mcx/expiries.
type MCXExpiryItem struct {
	Commodity  string `json:"commodity"`
	ExpiryDate string `json:"expiryDate"`
	FetchedAt  string `json:"fetchedAt"`
}

// MCXQuote is the nearest-expiry live futures quote returned by /api/mcx/prices. Prices are rupees a kilogram for both
// metals (Gold, which MCX quotes a 10 grams, is scaled up), so PriceUnit is always "KG"; QuoteUnit is MCX's own unit
// ("10 g", "1 kg").
type MCXQuote struct {
	Symbol      string `json:"symbol"`
	Expiry      string `json:"expiry"`
	LastPrice   string `json:"lastPrice"`
	Change      string `json:"change"`
	PerChange   string `json:"perChange"`
	PrevClose   string `json:"prevClose"`
	PriceUnit   string `json:"priceUnit"`
	QuoteUnit   string `json:"quoteUnit"`
	LastupdTime string `json:"lastupdTime"`
	// What the hourly store (mcxstore.go) keeps: prices in paise a kilogram, the time of the last trade, the day's lots
	// traded and open interest.
	pricePaise, openPaise, highPaise, lowPaise int64
	volume, openInterest                       int64
	updated                                    time.Time
}

// mcxKgString turns a price string in the quote's unit into rupees a kilogram, two decimals; "" stays "".
func mcxKgString(v string, factor float64) string {
	f, err := strconv.ParseFloat(strings.TrimSpace(v), 64)
	if err != nil {
		return v
	}
	return strconv.FormatFloat(math.Round(f*factor*100)/100, 'f', 2, 64)
}

type moneycontrolPriceResp struct {
	Code    string `json:"code"`
	Message string `json:"message"`
	Data    struct {
		Symbol       string `json:"symbol"`
		Expiry       string `json:"EXPIRY"`
		LastPrice    string `json:"lastPrice"`
		Change       string `json:"change"`
		PerChange    string `json:"perChange"`
		PrevClose    string `json:"prevClose"`
		PriceUnit    string `json:"priceUnit"`
		LastupdTime  string `json:"lastupdTime"`
		LastupdEpoch string `json:"lastupdEpoch"`
		OpenPrice    string `json:"openPrice"`
		HighPrice    string `json:"highPrice"`
		LowPrice     string `json:"lowPrice"`
		TradedVol    string `json:"tradedVol"`
		OpenInt      string `json:"openInt"`
	} `json:"data"`
}

// todayIST returns today's calendar date in Asia/Kolkata (YYYY-MM-DD), falling back to a fixed +05:30 offset
// when the container image has no tzdata database.
func todayIST() string {
	loc, err := time.LoadLocation("Asia/Kolkata")
	if err != nil {
		loc = time.FixedZone("IST", 5*3600+30*60)
	}
	return time.Now().In(loc).Format("2006-01-02")
}

func mcxGet(ctx context.Context, url string) ([]byte, int, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return nil, 0, err
	}
	req.Header.Set("User-Agent", mcxUserAgent)
	req.Header.Set("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,application/json;q=0.8,*/*;q=0.7")
	req.Header.Set("Accept-Language", "en-US,en;q=0.9")
	res, err := mcxHTTP.Do(req)
	if err != nil {
		return nil, 0, err
	}
	defer res.Body.Close()
	body, err := io.ReadAll(io.LimitReader(res.Body, 2<<20))
	return body, res.StatusCode, err
}

// fetchMCXExpiriesFromHTML reads the expiry <select> options from Moneycontrol's commodity futures page.
func fetchMCXExpiriesFromHTML(ctx context.Context, pageURL string) ([]string, error) {
	body, status, err := mcxGet(ctx, pageURL)
	if err != nil || status != http.StatusOK {
		return nil, err
	}
	today := todayIST()
	seen := map[string]struct{}{}
	for _, block := range mcxSelectRe.FindAllString(string(body), -1) {
		for _, m := range mcxOptionRe.FindAllStringSubmatch(block, -1) {
			if len(m) > 1 && m[1] >= today {
				seen[m[1]] = struct{}{}
			}
		}
	}
	return sortedKeys(seen), nil
}

// discoverMCXExpiriesFromPriceAPI probes priceapi.moneycontrol.com for active MCX contract expiries when
// the HTML page is gated behind a consent/bot redirect.
func discoverMCXExpiriesFromPriceAPI(ctx context.Context, symbol string) []string {
	today := todayIST()
	loc, err := time.LoadLocation("Asia/Kolkata")
	if err != nil {
		loc = time.FixedZone("IST", 5*3600+30*60)
	}
	now := time.Now().In(loc)
	start := time.Date(now.Year(), now.Month(), 1, 0, 0, 0, 0, time.UTC)

	var candidates []string
	days := []string{"05", "04", "03", "02", "01", "06"}
	for offset := 0; offset <= 10; offset++ {
		m := start.AddDate(0, offset, 0)
		ym := m.Format("2006-01")
		for _, d := range days {
			iso := ym + "-" + d
			if iso >= today {
				candidates = append(candidates, iso)
			}
		}
	}

	valid := map[string]struct{}{}
	const batchSize = 12
	for i := 0; i < len(candidates); i += batchSize {
		end := min(i+batchSize, len(candidates))
		batch := candidates[i:end]
		var mu sync.Mutex
		var wg sync.WaitGroup
		for _, exp := range batch {
			wg.Add(1)
			go func(exp string) {
				defer wg.Done()
				url := fmt.Sprintf("https://priceapi.moneycontrol.com/pricefeed/mcx/commodityfutures/%s?expiry=%s", symbol, exp)
				body, status, err := mcxGet(ctx, url)
				if err != nil || status != http.StatusOK {
					return
				}
				var parsed moneycontrolPriceResp
				if json.Unmarshal(body, &parsed) == nil && parsed.Code == "200" && parsed.Data.Expiry != "" {
					mu.Lock()
					valid[parsed.Data.Expiry] = struct{}{}
					mu.Unlock()
				}
			}(exp)
		}
		wg.Wait()
		if len(valid) >= 4 {
			break
		}
	}

	out := sortedKeys(valid)
	if len(out) > 4 {
		out = out[:4]
	}
	return out
}

func sortedKeys(m map[string]struct{}) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	slices.Sort(out)
	return out
}

func activeExpiriesFromDoc(doc mcxExpiryDoc) []MCXExpiryItem {
	today := todayIST()
	fetchedAt := doc.FetchedAt.UTC().Format(time.RFC3339)
	var out []MCXExpiryItem
	for _, d := range doc.Expiries {
		if d >= today {
			out = append(out, MCXExpiryItem{Commodity: doc.ID, ExpiryDate: d, FetchedAt: fetchedAt})
		}
	}
	if out == nil {
		out = []MCXExpiryItem{}
	}
	return out
}

func (a *App) readStoredMCXExpiries(ctx context.Context, commodity string) ([]MCXExpiryItem, error) {
	var doc mcxExpiryDoc
	err := a.db.Collection("mcx_expiries").FindOne(ctx, bson.M{"_id": commodity}).Decode(&doc)
	if err == mongo.ErrNoDocuments {
		return []MCXExpiryItem{}, nil
	}
	if err != nil {
		return nil, err
	}
	return activeExpiriesFromDoc(doc), nil
}

// refreshMCXExpiries fetches fresh active expiry dates from Moneycontrol and replaces the cached list.
func (a *App) refreshMCXExpiries(ctx context.Context, commodity string) ([]MCXExpiryItem, error) {
	pageURL, okURL := mcxPageURLMap[commodity]
	if !okURL {
		return nil, businessError("Unsupported commodity: " + commodity)
	}
	dates, _ := fetchMCXExpiriesFromHTML(ctx, pageURL)
	if len(dates) == 0 {
		dates = discoverMCXExpiriesFromPriceAPI(ctx, commodity)
	}
	if len(dates) == 0 {
		return nil, fmt.Errorf("unable to discover active expiry dates for %s", commodity)
	}
	now := time.Now().UTC()
	_, err := a.db.Collection("mcx_expiries").UpdateOne(
		ctx,
		bson.M{"_id": commodity},
		bson.M{"$set": bson.M{"expiries": dates, "fetched_at": now}},
		options.UpdateOne().SetUpsert(true),
	)
	if err != nil {
		return nil, err
	}
	return activeExpiriesFromDoc(mcxExpiryDoc{ID: commodity, Expiries: dates, FetchedAt: now}), nil
}

// ensureActiveMCXExpiries returns cached active expiries (>= today IST), refreshing automatically if none remain.
func (a *App) ensureActiveMCXExpiries(ctx context.Context, commodity string) ([]MCXExpiryItem, error) {
	items, err := a.readStoredMCXExpiries(ctx, commodity)
	if err != nil {
		return nil, err
	}
	if len(items) == 0 {
		return a.refreshMCXExpiries(ctx, commodity)
	}
	return items, nil
}

func (a *App) fetchMCXQuote(ctx context.Context, commodity string) (MCXQuote, error) {
	items, err := a.ensureActiveMCXExpiries(ctx, commodity)
	if err != nil {
		return MCXQuote{}, err
	}
	fetchOne := func(expiry string) (MCXQuote, bool, error) {
		url := fmt.Sprintf("https://priceapi.moneycontrol.com/pricefeed/mcx/commodityfutures/%s?expiry=%s", commodity, expiry)
		body, status, err := mcxGet(ctx, url)
		if err != nil {
			return MCXQuote{}, false, err
		}
		if status != http.StatusOK {
			return MCXQuote{}, false, fmt.Errorf("Moneycontrol returned HTTP %d for %s", status, commodity)
		}
		var parsed moneycontrolPriceResp
		if err := json.Unmarshal(body, &parsed); err != nil {
			return MCXQuote{}, false, err
		}
		if parsed.Code != "200" || parsed.Data.Expiry == "" {
			return MCXQuote{}, true, fmt.Errorf("%s", parsed.Message)
		}
		d := parsed.Data
		// Every price goes out a kilogram: Gold's "10GRMS" quote is multiplied by 100, Silver's "KGS" stays.
		factor := mcxKgFactor(commodity, d.PriceUnit)
		num := func(v string) float64 { f, _ := strconv.ParseFloat(strings.TrimSpace(v), 64); return f }
		q := MCXQuote{
			Symbol:       d.Symbol,
			Expiry:       d.Expiry,
			LastPrice:    mcxKgString(d.LastPrice, factor),
			Change:       mcxKgString(d.Change, factor),
			PerChange:    d.PerChange,
			PrevClose:    mcxKgString(d.PrevClose, factor),
			PriceUnit:    "KG",
			QuoteUnit:    mcxQuoteUnit(factor),
			LastupdTime:  d.LastupdTime,
			pricePaise:   paiseKg(num(d.LastPrice), factor),
			openPaise:    paiseKg(num(d.OpenPrice), factor),
			highPaise:    paiseKg(num(d.HighPrice), factor),
			lowPaise:     paiseKg(num(d.LowPrice), factor),
			volume:       int64(num(d.TradedVol)),
			openInterest: int64(num(d.OpenInt)),
		}
		if ms := int64(num(d.LastupdEpoch)); ms > 0 {
			q.updated = time.UnixMilli(ms)
		}
		return q, false, nil
	}

	quote, stale, err := fetchOne(items[0].ExpiryDate)
	if err == nil {
		return quote, nil
	}
	// If Moneycontrol rejected the cached expiry (e.g. contract rolled over), refresh once and retry.
	if stale {
		refreshed, rerr := a.refreshMCXExpiries(ctx, commodity)
		if rerr != nil {
			return MCXQuote{}, rerr
		}
		if len(refreshed) > 0 {
			quote, _, err = fetchOne(refreshed[0].ExpiryDate)
			if err == nil {
				return quote, nil
			}
		}
	}
	return MCXQuote{}, err
}

// mcxLive keeps the last quotes a minute: every dashboard that opens asks for them, and one read a minute serves all.
var mcxLive struct {
	sync.Mutex
	at   time.Time
	data gin.H
}

// mcxPrices: GET /api/mcx/prices returns the nearest-expiry MCX futures quote for SILVER and GOLD, rupees a kilogram.
func (a *App) mcxPrices(c *gin.Context) {
	mcxLive.Lock()
	if mcxLive.data != nil && time.Since(mcxLive.at) < time.Minute {
		data := mcxLive.data
		mcxLive.Unlock()
		ok(c, http.StatusOK, "MCX prices loaded", data)
		return
	}
	mcxLive.Unlock()
	ctx := c.Request.Context()
	var silver, gold MCXQuote
	g, gctx := errgroup.WithContext(ctx)
	g.Go(func() error {
		var err error
		silver, err = a.fetchMCXQuote(gctx, "SILVER")
		return err
	})
	g.Go(func() error {
		var err error
		gold, err = a.fetchMCXQuote(gctx, "GOLD")
		return err
	})
	if err := g.Wait(); err != nil {
		fail(c, http.StatusBadGateway, "Could not fetch MCX live prices right now")
		return
	}
	data := gin.H{
		"silver":    silver,
		"gold":      gold,
		"fetchedAt": time.Now().UTC().Format(time.RFC3339),
	}
	mcxLive.Lock()
	mcxLive.at, mcxLive.data = time.Now(), data
	mcxLive.Unlock()
	ok(c, http.StatusOK, "MCX prices loaded", data)
}

// mcxExpiries: GET /api/mcx/expiries returns active cached MCX expiry dates for SILVER and GOLD.
func (a *App) mcxExpiries(c *gin.Context) {
	ctx := c.Request.Context()
	var silver, gold []MCXExpiryItem
	g, gctx := errgroup.WithContext(ctx)
	g.Go(func() error {
		var err error
		silver, err = a.ensureActiveMCXExpiries(gctx, "SILVER")
		return err
	})
	g.Go(func() error {
		var err error
		gold, err = a.ensureActiveMCXExpiries(gctx, "GOLD")
		return err
	})
	if err := g.Wait(); err != nil {
		fail(c, http.StatusBadGateway, "Could not load MCX expiry dates")
		return
	}
	ok(c, http.StatusOK, "MCX expiries loaded", gin.H{"silver": silver, "gold": gold})
}

// mcxRefreshExpiries: POST /api/mcx/expiries/refresh forces re-fetching MCX expiries from Moneycontrol.
func (a *App) mcxRefreshExpiries(c *gin.Context) {
	ctx := c.Request.Context()
	var silver, gold []MCXExpiryItem
	g, gctx := errgroup.WithContext(ctx)
	g.Go(func() error {
		var err error
		silver, err = a.refreshMCXExpiries(gctx, "SILVER")
		return err
	})
	g.Go(func() error {
		var err error
		gold, err = a.refreshMCXExpiries(gctx, "GOLD")
		return err
	})
	if err := g.Wait(); err != nil {
		fail(c, http.StatusBadGateway, "Could not refresh MCX expiry dates")
		return
	}
	ok(c, http.StatusOK, "MCX expiries refreshed", gin.H{"silver": silver, "gold": gold})
}
