package app

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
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
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"golang.org/x/sync/errgroup"
)

// MCX Silver and Gold futures expiries and live quotes from Moneycontrol.
// Market expiry dates are global (the same for every company), so mcx_expiries stores one document per
// commodity ("SILVER", "GOLD") rather than duplicating them per company: market data shared by all companies by design,
// so it holds no tid. Root alone manages them, on the master console (/api/root/mcx): it re-fetches them, adds a date,
// removes one and sets the default contract every company's price follows. Everyone else only reads them.
//
// At least minMCXExpiries active contracts of each metal are kept. When one passes (or root removes one) and fewer are
// left, the next read fetches fresh dates from Moneycontrol by itself; the server also fetches them once a day (autoMCX).
//
//	mcx_expiries  _id "GOLD", expiries (fetched dates), fetched_at, add (dates root added), del (dates root removed:
//	              never shown, even when Moneycontrol lists them again), def (root's default; blank or passed: the
//	              nearest), by and u_at (root's last change)
//	mcx_quotes    _id "GOLD:2026-12-04:20261127235456" (symbol, contract, Moneycontrol's last-update stamp), sym, exp,
//	              at (the last trade), d (Moneycontrol's whole quote, every field as it sends it), f_at and u_at. The
//	              same trade read twice is one document.

const mcxUserAgent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

// minMCXExpiries is how many active contracts of each metal are kept at least, so the price can roll to the next one.
const minMCXExpiries = 3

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
	Added     []string  `bson:"add,omitempty"`
	Removed   []string  `bson:"del,omitempty"`
	Default   string    `bson:"def,omitempty"`
	By        string    `bson:"by,omitempty"`
	UpdatedAt time.Time `bson:"u_at,omitempty"`
}

// MCXExpiryItem is one active expiry date returned by /api/mcx/expiries and the master console. Source is "auto"
// (fetched from Moneycontrol) or "root" (added by root); Default marks the contract every company's price follows.
type MCXExpiryItem struct {
	Commodity  string `json:"commodity"`
	ExpiryDate string `json:"expiryDate"`
	FetchedAt  string `json:"fetchedAt"`
	Source     string `json:"source"`
	Default    bool   `json:"default,omitempty"`
}

// MCXQuote is a contract's live futures quote returned by /api/mcx/prices. Prices are rupees a kilogram for both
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
	// The day's open, high and low, rupees a kilogram like the price, for the Alt+R rates window.
	Open string `json:"open,omitempty"`
	High string `json:"high,omitempty"`
	Low  string `json:"low,omitempty"`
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

// discoverMCXExpiries probes priceapi.moneycontrol.com month by month for active contracts (MCX contracts expire in a
// month's first days) when the HTML page is gated behind a consent or bot redirect, or lists too few. It looks up to
// 14 months ahead and stops once it has found minMCXExpiries+1 that root has not removed (skip). Every quote that
// answers is kept whole in mcx_quotes.
func (a *App) discoverMCXExpiries(ctx context.Context, symbol string, skip []string) []string {
	today := todayIST()
	loc, err := time.LoadLocation("Asia/Kolkata")
	if err != nil {
		loc = time.FixedZone("IST", 5*3600+30*60)
	}
	now := time.Now().In(loc)
	start := time.Date(now.Year(), now.Month(), 1, 0, 0, 0, 0, time.UTC)

	valid := map[string]struct{}{}
	wanted := func() bool {
		n := 0
		for d := range valid {
			if !slices.Contains(skip, d) {
				n++
			}
		}
		return n > minMCXExpiries
	}
	days := []string{"05", "04", "03", "02", "01", "06"}
	// Two months at a time, every candidate day of them at once.
	for offset := 0; offset <= 14 && !wanted(); offset += 2 {
		var batch []string
		for o := offset; o < offset+2; o++ {
			ym := start.AddDate(0, o, 0).Format("2006-01")
			for _, d := range days {
				if iso := ym + "-" + d; iso >= today {
					batch = append(batch, iso)
				}
			}
		}
		var mu sync.Mutex
		var wg sync.WaitGroup
		for _, exp := range batch {
			wg.Add(1)
			go func(exp string) {
				defer wg.Done()
				if _, stale, err := a.mcxQuoteFor(ctx, symbol, exp); err == nil && !stale {
					mu.Lock()
					valid[exp] = struct{}{}
					mu.Unlock()
				}
			}(exp)
		}
		wg.Wait()
	}
	out := sortedKeys(valid)
	if len(out) > 6 {
		out = out[:6]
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

// mcxDates joins date lists into one, sorted, each date once.
func mcxDates(lists ...[]string) []string {
	seen := map[string]struct{}{}
	for _, l := range lists {
		for _, d := range l {
			if d != "" {
				seen[d] = struct{}{}
			}
		}
	}
	return sortedKeys(seen)
}

// activeExpiriesFromDoc is a metal's active contracts: the fetched dates and root's own, less the ones root removed,
// from today (IST) on, nearest first. The default is root's choice while it is active, else the nearest.
func activeExpiriesFromDoc(doc mcxExpiryDoc) []MCXExpiryItem {
	today := todayIST()
	fetchedAt := ""
	if !doc.FetchedAt.IsZero() {
		fetchedAt = doc.FetchedAt.UTC().Format(time.RFC3339)
	}
	out := []MCXExpiryItem{}
	for _, d := range mcxDates(doc.Expiries, doc.Added) {
		if d < today || slices.Contains(doc.Removed, d) {
			continue
		}
		src := "auto"
		if !slices.Contains(doc.Expiries, d) {
			src = "root"
		}
		out = append(out, MCXExpiryItem{Commodity: doc.ID, ExpiryDate: d, FetchedAt: fetchedAt, Source: src, Default: d == doc.Default})
	}
	if len(out) > 0 && !slices.ContainsFunc(out, func(i MCXExpiryItem) bool { return i.Default }) {
		out[0].Default = true
	}
	return out
}

// defaultMCXExpiry is the contract every company's price follows: the one marked default.
func defaultMCXExpiry(items []MCXExpiryItem) string {
	for _, i := range items {
		if i.Default {
			return i.ExpiryDate
		}
	}
	if len(items) > 0 {
		return items[0].ExpiryDate
	}
	return ""
}

// readMCXExpiryDoc is a metal's stored expiries; one never fetched yet reads empty.
func (a *App) readMCXExpiryDoc(ctx context.Context, commodity string) (mcxExpiryDoc, error) {
	doc := mcxExpiryDoc{ID: commodity}
	err := a.db.Collection("mcx_expiries").FindOne(ctx, bson.M{"_id": commodity}).Decode(&doc)
	if errors.Is(err, docdb.ErrNoDocuments) {
		return mcxExpiryDoc{ID: commodity}, nil
	}
	return doc, err
}

// refreshMCXExpiries fetches fresh active expiry dates from Moneycontrol and stores them. The futures page comes first;
// when it lists fewer than minMCXExpiries the price feed is probed for more, and when even that falls short the dates
// fetched before that have not passed are kept with them. Root's own and removed dates stay as root left them.
func (a *App) refreshMCXExpiries(ctx context.Context, commodity string) ([]MCXExpiryItem, error) {
	pageURL, okURL := mcxPageURLMap[commodity]
	if !okURL {
		return nil, businessError("Unsupported commodity: " + commodity)
	}
	doc, err := a.readMCXExpiryDoc(ctx, commodity)
	if err != nil {
		return nil, err
	}
	enough := func(dates []string) bool {
		probe := doc
		probe.Expiries = dates
		return len(activeExpiriesFromDoc(probe)) >= minMCXExpiries
	}
	dates, _ := fetchMCXExpiriesFromHTML(ctx, pageURL)
	if !enough(dates) {
		dates = mcxDates(dates, a.discoverMCXExpiries(ctx, commodity, doc.Removed))
	}
	if !enough(dates) {
		today := todayIST()
		dates = mcxDates(dates, slices.DeleteFunc(slices.Clone(doc.Expiries), func(d string) bool { return d < today }))
	}
	if len(dates) == 0 {
		return nil, fmt.Errorf("unable to discover active expiry dates for %s", commodity)
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.db.Collection("mcx_expiries").UpdateOne(ctx, bson.M{"_id": commodity},
		bson.M{"$set": bson.M{"expiries": dates, "fetched_at": now}}, options.UpdateOne().SetUpsert(true)); err != nil {
		return nil, err
	}
	mcxForget()
	doc.Expiries, doc.FetchedAt = dates, now
	return activeExpiriesFromDoc(doc), nil
}

// mcxTried is when each metal's expiries were last fetched because too few were left: while some are, they are asked
// again at most every 15 minutes, so a Moneycontrol that lists only two is not asked on every quote.
var mcxTried struct {
	sync.Mutex
	at map[string]time.Time
}

func mcxMayTry(commodity string) bool {
	mcxTried.Lock()
	defer mcxTried.Unlock()
	if mcxTried.at == nil {
		mcxTried.at = map[string]time.Time{}
	}
	if time.Since(mcxTried.at[commodity]) < 15*time.Minute {
		return false
	}
	mcxTried.at[commodity] = time.Now()
	return true
}

// ensureActiveMCXExpiries returns a metal's active expiries (>= today IST). When fewer than minMCXExpiries are left (one
// expired, or root removed one) it fetches fresh ones by itself: at once when none is left, else at most every 15 minutes,
// keeping the ones left should Moneycontrol not answer.
func (a *App) ensureActiveMCXExpiries(ctx context.Context, commodity string) ([]MCXExpiryItem, error) {
	doc, err := a.readMCXExpiryDoc(ctx, commodity)
	if err != nil {
		return nil, err
	}
	items := activeExpiriesFromDoc(doc)
	if len(items) >= minMCXExpiries || (len(items) > 0 && !mcxMayTry(commodity)) {
		return items, nil
	}
	fresh, err := a.refreshMCXExpiries(ctx, commodity)
	if err != nil {
		if len(items) > 0 {
			log.Printf("mcx expiries %s: %v", commodity, err)
			return items, nil
		}
		return nil, err
	}
	return fresh, nil
}

// mcxQuoteFor reads one contract's live quote from Moneycontrol and keeps its whole reply (keepMCXQuote). stale says
// Moneycontrol does not know the contract (it expired or never was).
func (a *App) mcxQuoteFor(ctx context.Context, commodity, expiry string) (MCXQuote, bool, error) {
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
	var whole struct {
		Data map[string]any `json:"data"`
	}
	if json.Unmarshal(body, &whole) == nil {
		a.keepMCXQuote(ctx, commodity, whole.Data)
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
		Open:         mcxKgString(d.OpenPrice, factor),
		High:         mcxKgString(d.HighPrice, factor),
		Low:          mcxKgString(d.LowPrice, factor),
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

// keepMCXQuote stores Moneycontrol's whole quote of a contract in mcx_quotes, every field as Moneycontrol sends it (bid
// and ask, open interest and its build-up, lot size, traded value…), one document a trade: the same last-update stamp
// read again keeps the one document. It is written apart from the request, so a closed page does not lose it.
func (a *App) keepMCXQuote(ctx context.Context, sym string, data map[string]any) {
	exp, _ := data["EXPIRY"].(string)
	if exp == "" {
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	stamp, _ := data["lastupd"].(string)
	if stamp == "" {
		stamp = now.Format("20060102150405")
	}
	at := now
	if ms, err := strconv.ParseInt(fmt.Sprint(data["lastupdEpoch"]), 10, 64); err == nil && ms > 0 {
		at = time.UnixMilli(ms).UTC()
	}
	ctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 10*time.Second)
	defer cancel()
	if _, err := a.db.Collection("mcx_quotes").UpdateOne(ctx, bson.M{"_id": sym + ":" + exp + ":" + stamp},
		bson.M{"$set": bson.M{"sym": sym, "exp": exp, "at": at, "d": data, "u_at": now}, "$setOnInsert": bson.M{"f_at": now}},
		options.UpdateOne().SetUpsert(true)); err != nil {
		log.Printf("mcx quote %s %s: %v", sym, exp, err)
	}
}

// fetchMCXQuote reads a metal's live quote: of the default contract (root's choice, else the nearest), or of the nearest
// one when explicitly requested. A contract Moneycontrol no longer knows has the expiries fetched again once, and the
// nearest one is tried when root's default still fails.
func (a *App) fetchMCXQuote(ctx context.Context, commodity string, nearest bool) (MCXQuote, error) {
	items, err := a.ensureActiveMCXExpiries(ctx, commodity)
	if err != nil {
		return MCXQuote{}, err
	}
	if len(items) == 0 {
		return MCXQuote{}, fmt.Errorf("no active %s contract", commodity)
	}
	pick := func(items []MCXExpiryItem) string {
		if nearest {
			return items[0].ExpiryDate
		}
		return defaultMCXExpiry(items)
	}
	quote, stale, err := a.mcxQuoteFor(ctx, commodity, pick(items))
	if err == nil || !stale {
		return quote, err
	}
	// Moneycontrol rejected the contract (it rolled over, or root added a day it does not know): fetch again, once.
	if refreshed, rerr := a.refreshMCXExpiries(ctx, commodity); rerr == nil && len(refreshed) > 0 {
		items = refreshed
		if quote, _, err = a.mcxQuoteFor(ctx, commodity, pick(items)); err == nil {
			return quote, nil
		}
	}
	if pick(items) != items[0].ExpiryDate {
		quote, _, err = a.mcxQuoteFor(ctx, commodity, items[0].ExpiryDate)
	}
	return quote, err
}

// mcxLive keeps the last quotes a minute: every dashboard that opens asks for them, and one read a minute serves all.
var mcxLive struct {
	sync.Mutex
	at   time.Time
	data gin.H
}

// mcxForget drops the kept quotes: the expiries or root's default changed, so the next read follows them.
func mcxForget() {
	mcxLive.Lock()
	mcxLive.data = nil
	mcxLive.Unlock()
}

// canLiveRate: root, and the people root lets in (User.LiveRate, root.go liveRateAccess), can see live rates.
func canLiveRate(u User) bool { return u.Root || u.LiveRate }

// mcxPrices: GET /api/mcx/prices returns the default contract's MCX futures quote for SILVER and GOLD, rupees a
// kilogram: the dashboard and the Alt+R rates window of every page.
func (a *App) mcxPrices(c *gin.Context) {
	if !canLiveRate(actor(c)) {
		fail(c, 403, "Live rates are for the root account and the people it lets in")
		return
	}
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
		silver, err = a.fetchMCXQuote(gctx, "SILVER", false)
		return err
	})
	g.Go(func() error {
		var err error
		gold, err = a.fetchMCXQuote(gctx, "GOLD", false)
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

// mcxExpiries: GET /api/mcx/expiries returns the active MCX expiry dates for SILVER and GOLD, the default marked. They are
// the same for every company; only root changes them (master console).
func (a *App) mcxExpiries(c *gin.Context) {
	if !canLiveRate(actor(c)) {
		fail(c, 403, "Live rates are for the root account and the people it lets in")
		return
	}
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

// refreshMCXDaily fetches both metals' expiries again, once a day (autoMCX), so a contract Moneycontrol adds shows
// before one is needed.
func (a *App) refreshMCXDaily() {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	for _, sym := range mcxSymbols {
		if _, err := a.refreshMCXExpiries(ctx, sym); err != nil {
			log.Printf("mcx expiries %s: %v", sym, err)
		}
	}
}

// ----- the master console's MCX tab (root only) -----

// mcxKept is the last quote kept of a contract (mcx_quotes), rupees a kilogram.
type mcxKept struct {
	LastPrice string    `json:"lastPrice"`
	Change    string    `json:"change"`
	PerChange string    `json:"perChange"`
	Updated   string    `json:"updated"`
	At        time.Time `json:"at"`
}

// mcxRootMetal is one metal on the master console's MCX tab.
type mcxRootMetal struct {
	Commodity string             `json:"commodity"`
	Expiries  []MCXExpiryItem    `json:"expiries"`
	Removed   []string           `json:"removed"`
	Default   string             `json:"default"` // root's choice; blank: the nearest
	Shown     string             `json:"shown"`   // the contract every company's price follows now
	FetchedAt string             `json:"fetchedAt,omitempty"`
	ChangedAt string             `json:"changedAt,omitempty"`
	Quotes    map[string]mcxKept `json:"quotes"` // by expiry
	Kept      int64              `json:"kept"`   // quotes of this metal stored
}

// mcxRootMetalOf reads a metal's expiries (fetching fresh ones should too few be left) and each active contract's last
// kept quote.
func (a *App) mcxRootMetalOf(ctx context.Context, sym string) (mcxRootMetal, error) {
	if _, err := a.ensureActiveMCXExpiries(ctx, sym); err != nil {
		log.Printf("mcx expiries %s: %v", sym, err)
	}
	doc, err := a.readMCXExpiryDoc(ctx, sym)
	if err != nil {
		return mcxRootMetal{}, err
	}
	today := todayIST()
	m := mcxRootMetal{Commodity: sym, Expiries: activeExpiriesFromDoc(doc), Removed: []string{}, Quotes: map[string]mcxKept{}}
	for _, d := range doc.Removed {
		if d >= today {
			m.Removed = append(m.Removed, d)
		}
	}
	slices.Sort(m.Removed)
	if slices.ContainsFunc(m.Expiries, func(i MCXExpiryItem) bool { return i.ExpiryDate == doc.Default }) {
		m.Default = doc.Default
	}
	m.Shown = defaultMCXExpiry(m.Expiries)
	if !doc.FetchedAt.IsZero() {
		m.FetchedAt = doc.FetchedAt.UTC().Format(time.RFC3339)
	}
	if !doc.UpdatedAt.IsZero() {
		m.ChangedAt = doc.UpdatedAt.UTC().Format(time.RFC3339)
	}
	for _, e := range m.Expiries {
		var q struct {
			At time.Time         `bson:"at"`
			D  map[string]string `bson:"d"`
		}
		err := a.db.Collection("mcx_quotes").FindOne(ctx, bson.M{"sym": sym, "exp": e.ExpiryDate}, options.FindOne().SetSort(bson.D{{Key: "at", Value: -1}}).SetProjection(bson.M{"at": 1, "d.lastPrice": 1, "d.change": 1, "d.perChange": 1, "d.priceUnit": 1, "d.lastupdTime": 1})).Decode(&q)
		if err != nil {
			continue
		}
		factor := mcxKgFactor(sym, q.D["priceUnit"])
		m.Quotes[e.ExpiryDate] = mcxKept{LastPrice: mcxKgString(q.D["lastPrice"], factor), Change: mcxKgString(q.D["change"], factor), PerChange: q.D["perChange"], Updated: q.D["lastupdTime"], At: q.At}
	}
	m.Kept, _ = a.db.Collection("mcx_quotes").CountDocuments(ctx, bson.M{"sym": sym})
	return m, nil
}

// mcxRootState is both metals for the master console.
func (a *App) mcxRootState(ctx context.Context) (gin.H, error) {
	var gold, silver mcxRootMetal
	g, gctx := errgroup.WithContext(ctx)
	g.Go(func() (err error) { gold, err = a.mcxRootMetalOf(gctx, "GOLD"); return })
	g.Go(func() (err error) { silver, err = a.mcxRootMetalOf(gctx, "SILVER"); return })
	if err := g.Wait(); err != nil {
		return nil, err
	}
	return gin.H{"gold": gold, "silver": silver, "minimum": minMCXExpiries}, nil
}

// rootMCX: GET /api/root/mcx is the master console's MCX tab: each metal's active expiries (fetched or root's own, the
// default marked), the ones root removed, when they were fetched, and each contract's last kept quote.
func (a *App) rootMCX(c *gin.Context) {
	st, err := a.mcxRootState(c.Request.Context())
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "MCX expiries", st)
}

// rootMCXRefresh: POST /api/root/mcx/refresh fetches both metals' expiries from Moneycontrol now, and every active
// contract's quote, so the tab shows each one's price.
func (a *App) rootMCXRefresh(c *gin.Context) {
	ctx := c.Request.Context()
	g, gctx := errgroup.WithContext(ctx)
	for _, sym := range mcxSymbols {
		g.Go(func() error {
			items, err := a.refreshMCXExpiries(gctx, sym)
			if err != nil {
				return err
			}
			var wg sync.WaitGroup
			for _, e := range items {
				wg.Add(1)
				go func() { defer wg.Done(); _, _, _ = a.mcxQuoteFor(gctx, sym, e.ExpiryDate) }()
			}
			wg.Wait()
			return nil
		})
	}
	if err := g.Wait(); err != nil {
		log.Printf("mcx refresh: %v", err)
		fail(c, http.StatusBadGateway, "Moneycontrol did not answer with expiry dates; try again in a few minutes")
		return
	}
	st, err := a.mcxRootState(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "fetched MCX expiries", "mcx_expiries", "all", "MCX expiry dates were fetched again from Moneycontrol", nil, nil); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "MCX expiries fetched again", st)
}

// mcxRootInput is root's change to a metal's expiries: a commodity (GOLD or SILVER) and a date, YYYY-MM-DD.
type mcxRootInput struct {
	Commodity string `json:"commodity"`
	Date      string `json:"date"`
}

// mcxRootChange checks the commodity and date of root's change (a blank date only where blank allows it) and gives the
// metal's document as it was.
func (a *App) mcxRootChange(c *gin.Context, in *mcxRootInput, blank bool) (mcxExpiryDoc, bool) {
	in.Commodity, in.Date = strings.ToUpper(strings.TrimSpace(in.Commodity)), strings.TrimSpace(in.Date)
	if !slices.Contains(mcxSymbols, in.Commodity) {
		fail(c, 400, "Choose GOLD or SILVER")
		return mcxExpiryDoc{}, false
	}
	if !(blank && in.Date == "") {
		if _, err := time.Parse("2006-01-02", in.Date); err != nil {
			fail(c, 400, "Enter the expiry date as YYYY-MM-DD")
			return mcxExpiryDoc{}, false
		}
	}
	doc, err := a.readMCXExpiryDoc(c.Request.Context(), in.Commodity)
	if err != nil {
		dbError(c, err)
		return mcxExpiryDoc{}, false
	}
	return doc, true
}

// mcxRootSave writes root's change to a metal's expiries, audits it and replies with the tab's state.
func (a *App) mcxRootSave(c *gin.Context, in mcxRootInput, before mcxExpiryDoc, update bson.M, words string) {
	ctx := c.Request.Context()
	set, _ := update["$set"].(bson.M)
	if set == nil {
		set = bson.M{}
	}
	set["by"], set["u_at"] = actor(c).ID, time.Now().UTC().Truncate(time.Millisecond)
	update["$set"] = set
	if _, err := a.db.Collection("mcx_expiries").UpdateOne(ctx, bson.M{"_id": in.Commodity}, update, options.UpdateOne().SetUpsert(true)); err != nil {
		dbError(c, err)
		return
	}
	mcxForget()
	after, err := a.readMCXExpiryDoc(ctx, in.Commodity)
	if err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "changed MCX expiries", "mcx_expiries", in.Commodity, words, before, after); err != nil {
		dbError(c, err)
		return
	}
	// Fewer than the minimum left (root removed one): fresh dates are fetched now rather than on the next quote.
	if len(activeExpiriesFromDoc(after)) < minMCXExpiries {
		if _, err := a.refreshMCXExpiries(ctx, in.Commodity); err != nil {
			log.Printf("mcx expiries %s: %v", in.Commodity, err)
		}
	}
	if strings.Contains(words, "follows") {
		go safely("mcx history refresh", a.fillMCXHistory)
	}
	st, err := a.mcxRootState(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, words, st)
}

// rootMCXAdd: POST /api/root/mcx/expiries {commodity, date} adds an expiry date for every company. Moneycontrol is asked
// whether the contract exists first; a day it does not know is refused, and one it could not be asked about is added.
func (a *App) rootMCXAdd(c *gin.Context) {
	var in mcxRootInput
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid expiry", err)
		return
	}
	before, okIn := a.mcxRootChange(c, &in, false)
	if !okIn {
		return
	}
	if in.Date < todayIST() {
		fail(c, 422, "That expiry date has passed")
		return
	}
	name := strings.ToLower(in.Commodity)
	words := "MCX " + name + " expiry " + dateLabel(in.Date) + " added"
	if _, stale, err := a.mcxQuoteFor(c.Request.Context(), in.Commodity, in.Date); stale {
		fail(c, 422, "Moneycontrol has no MCX "+name+" contract expiring on "+dateLabel(in.Date))
		return
	} else if err != nil {
		words += "; Moneycontrol could not be asked about it now"
	}
	a.mcxRootSave(c, in, before, bson.M{"$addToSet": bson.M{"add": in.Date}, "$pull": bson.M{"del": in.Date}}, words)
}

// rootMCXRemove: DELETE /api/root/mcx/expiries/:commodity/:date removes an expiry date for every company. It stays
// removed when Moneycontrol lists it again; adding it again brings it back. Removing the default makes the nearest the
// default.
func (a *App) rootMCXRemove(c *gin.Context) {
	in := mcxRootInput{Commodity: c.Param("commodity"), Date: c.Param("date")}
	before, okIn := a.mcxRootChange(c, &in, false)
	if !okIn {
		return
	}
	update := bson.M{"$addToSet": bson.M{"del": in.Date}, "$pull": bson.M{"add": in.Date}}
	if before.Default == in.Date {
		update["$unset"] = bson.M{"def": ""}
	}
	a.mcxRootSave(c, in, before, update, "MCX "+strings.ToLower(in.Commodity)+" expiry "+dateLabel(in.Date)+" removed")
}

// rootMCXDefault: PUT /api/root/mcx/default {commodity, date} sets the contract every company's MCX price follows; a
// blank date follows the nearest. The date must be one of the metal's active expiries.
func (a *App) rootMCXDefault(c *gin.Context) {
	var in mcxRootInput
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid default expiry", err)
		return
	}
	before, okIn := a.mcxRootChange(c, &in, true)
	if !okIn {
		return
	}
	name := strings.ToLower(in.Commodity)
	if in.Date == "" {
		a.mcxRootSave(c, in, before, bson.M{"$unset": bson.M{"def": ""}}, "MCX "+name+" now follows the nearest expiry")
		return
	}
	if !slices.ContainsFunc(activeExpiriesFromDoc(before), func(i MCXExpiryItem) bool { return i.ExpiryDate == in.Date }) {
		fail(c, 422, "Add that expiry date first; only an active one can be the default")
		return
	}
	a.mcxRootSave(c, in, before, bson.M{"$set": bson.M{"def": in.Date}}, "MCX "+name+" now follows the "+dateLabel(in.Date)+" expiry")
}

// dateLabel writes a YYYY-MM-DD date as people read it, "4 Dec 2026"; anything else stays as it is.
func dateLabel(d string) string {
	t, err := time.Parse("2006-01-02", d)
	if err != nil {
		return d
	}
	return t.Format("2 Jan 2006")
}
