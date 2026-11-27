package app

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"math/bits"
	"net"
	"net/http"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Sign-in risk check (riskCheck): every call that tries a password, code or M-Pin before signing in is scored first,
// from what costs almost nothing to read, so a script guessing passwords costs the server a few Redis reads, not a
// bcrypt hash each.
//
//   - The TLS fingerprint, when this API terminates TLS itself: a hash of what the client's TLS stack offers in its
//     Client Hello (version, cipher suites, extensions, signature schemes, ALPN), the way JA4 does. Chrome and Edge put
//     GREASE values in theirs; Go, Python and curl do not, so a Chrome User-Agent on such a stack is a disguise.
//   - The request's headers: no User-Agent, a tool's (curl, python-requests…), no Accept-Language, or a browser's
//     User-Agent without the Sec-Fetch headers every current browser sends.
//   - How the client has failed lately: wrong passwords, codes and M-Pins from its address, from its fingerprint
//     (which stays when a script hops addresses), and on the login it tries, from anywhere.
//   - A browser that signed in here before (its device cookie) counts in its favour.
//
// Dropped and locked tries are also suspicious points for the browser (strike, block.go): a client that keeps at it
// is blocked from the whole API, not only from signing in.
//
// Low risk goes through. Medium risk is challenged (428): the reply holds a small proof of work, which the app solves
// in a fraction of a second and sends back in X-Risk-Proof; it costs a script farm far more than one person. High risk
// is dropped at once (403, connection closed): the server stops it before any password is tried, so it never signs in
// and never shows among the account's devices. Five wrong tries from one client (its address and fingerprint) lock it
// for 15 minutes, answered before anything is checked. Each decision on a login is kept in MongoDB (signins) for 30 days
// for its account to read (Settings → Devices and safety → Sign-in safety). They were kept in Redis until 2026-11-23,
// which without USE_REDIS lives inside the API and lost them on every restart, so the page showed nothing.

const (
	riskMedium   = 30                  // from this score a sign-in is challenged
	riskHigh     = 70                  // and from this one dropped
	riskLockAt   = 5                   // wrong tries from one client before it is locked for failWindow
	riskLogLen   = 50                  // decisions an account reads, newest first
	riskLogTTL   = 30 * 24 * time.Hour // how long MongoDB keeps a decision (signins' TTL index)
	riskWideTTL  = time.Hour           // how long an address's or a fingerprint's failures count
	proofTTL     = 2 * time.Minute
	knownTTL     = 90 * 24 * time.Hour
	riskKeyStart = "annexprime:risk:"
)

// tlsHello is what the risk check reads of a connection's Client Hello.
type tlsHello struct {
	FP     string // JA4-like: t13d1516h2_<ciphers>_<extensions and signature schemes>
	GREASE bool   // the client sent GREASE values, as Chromium does
	ALPN   bool
	Exts   int
	TLS13  bool
}

// hellos holds each open TLS connection's Client Hello by its remote address, until the connection closes.
var hellos sync.Map

func grease(v uint16) bool { return v&0x0f0f == 0x0a0a && v>>8 == v&0xff }

func hash12(s string) string {
	sum := sha256.Sum256([]byte(s))
	return hex.EncodeToString(sum[:6])
}

// helloOf fingerprints a Client Hello: sorted cipher suites and extensions (without GREASE, and without SNI and ALPN,
// which JA4 also leaves out of the hash), and the signature schemes in the order sent.
func helloOf(h *tls.ClientHelloInfo) tlsHello {
	out := tlsHello{ALPN: len(h.SupportedProtos) > 0}
	var ciphers, exts, sigs []string
	for _, c := range h.CipherSuites {
		if grease(c) {
			out.GREASE = true
			continue
		}
		ciphers = append(ciphers, fmt.Sprintf("%04x", c))
	}
	for _, e := range h.Extensions {
		if grease(e) {
			out.GREASE = true
			continue
		}
		out.Exts++
		if e != 0x0000 && e != 0x0010 {
			exts = append(exts, fmt.Sprintf("%04x", e))
		}
	}
	for _, s := range h.SignatureSchemes {
		sigs = append(sigs, fmt.Sprintf("%04x", uint16(s)))
	}
	slices.Sort(ciphers)
	slices.Sort(exts)
	version := "12"
	for _, v := range h.SupportedVersions {
		if v == tls.VersionTLS13 {
			version, out.TLS13 = "13", true
		}
	}
	sni := "i"
	if h.ServerName != "" {
		sni = "d"
	}
	alpn := "00"
	if out.ALPN {
		alpn = map[bool]string{true: "h2", false: "h1"}[h.SupportedProtos[0] == "h2"]
	}
	out.FP = fmt.Sprintf("t%s%s%02d%02d%s_%s_%s", version, sni, min(len(ciphers), 99), min(out.Exts, 99), alpn, hash12(strings.Join(ciphers, ",")), hash12(strings.Join(exts, ",")+"_"+strings.Join(sigs, ",")))
	return out
}

// NoteHello is the TLS server's GetConfigForClient: it keeps the Client Hello's fingerprint for the requests on that
// connection, and changes nothing in the handshake.
func NoteHello(h *tls.ClientHelloInfo) (*tls.Config, error) {
	if h.Conn != nil {
		hellos.Store(h.Conn.RemoteAddr().String(), helloOf(h))
	}
	return nil, nil
}

// ConnState forgets a connection's Client Hello when it closes.
func ConnState(conn net.Conn, state http.ConnState) {
	if state == http.StateClosed || state == http.StateHijacked {
		hellos.Delete(conn.RemoteAddr().String())
	}
}

// helloFor is the Client Hello of the connection a request came on: none over plain HTTP, or behind a proxy that
// ends TLS itself.
func helloFor(r *http.Request) (tlsHello, bool) {
	if r.TLS == nil {
		return tlsHello{}, false
	}
	h, ok := hellos.Load(r.RemoteAddr)
	if !ok {
		return tlsHello{}, false
	}
	return h.(tlsHello), true
}

var (
	toolAgent    = regexp.MustCompile(`curl|wget|python|httpie|go-http-client|okhttp|java/|libwww|scrapy|node-fetch|axios|undici|postman|insomnia|headless|phantomjs|selenium|puppeteer|playwright|bot\b|spider|crawler`)
	browserAgent = regexp.MustCompile(`^Mozilla/5\.0 .*(Chrome|Firefox|Safari|Edg|OPR)/`)
)

// chromium: a User-Agent of Chrome, Edge or Opera on a desktop or Android, whose TLS stack sends GREASE.
func chromium(agent string) bool {
	return (strings.Contains(agent, "Chrome/") || strings.Contains(agent, "Edg/")) && !strings.Contains(agent, "CriOS/") && !strings.Contains(agent, "iPhone") && !strings.Contains(agent, "iPad")
}

// RiskEvent is one decision on a sign-in, as its account reads it.
type RiskEvent struct {
	At       time.Time `bson:"at" json:"at"`
	Action   string    `bson:"action" json:"action"`     // sign-in, M-Pin sign-in, code, register or reset
	Decision string    `bson:"decision" json:"decision"` // signed in, went through, wrong, challenged, dropped or locked
	Level    string    `bson:"level" json:"level"`       // low, medium or high
	Score    int       `bson:"score" json:"score"`
	IP       string    `bson:"ip" json:"ip"`
	Device   string    `bson:"device" json:"device"`
	Reasons  []string  `bson:"reasons,omitempty" json:"reasons,omitempty"`
}

// signInDoc is a RiskEvent as the signins collection keeps it: under the hash of the login it named (lk), so the
// collection never lists people's emails, and removed by MongoDB 30 days after it happened (TTL index on at).
type signInDoc struct {
	ID        string `bson:"_id"`
	Login     string `bson:"lk"`
	RiskEvent `bson:",inline"`
}

func riskKey(parts ...string) string { return riskKeyStart + strings.Join(parts, ":") }

// loginHash hides the login a decision is kept under.
func loginHash(login string) string {
	sum := sha256.Sum256([]byte(strings.ToLower(strings.TrimSpace(login))))
	return hex.EncodeToString(sum[:])
}

// peekLogin reads the email or username a sign-in call names, and leaves its body for the handler to read again.
func peekLogin(c *gin.Context) string {
	if c.Request.Body == nil {
		return ""
	}
	body, err := io.ReadAll(io.LimitReader(c.Request.Body, 64<<10))
	c.Request.Body = io.NopCloser(bytes.NewReader(body))
	if err != nil {
		return ""
	}
	var in struct {
		Login string `json:"login"`
		Email string `json:"email"`
	}
	_ = json.Unmarshal(body, &in)
	login := in.Login
	if login == "" {
		login = in.Email
	}
	if login = strings.ToLower(strings.TrimSpace(login)); len(login) > 254 {
		return ""
	}
	return login
}

// riskCheck scores a sign-in call and lets it through, challenges it or drops it; afterwards it counts how it went.
// action names the call in the account's log.
func (a *App) riskCheck(action string) gin.HandlerFunc {
	return func(c *gin.Context) {
		ctx, ip, agent := c.Request.Context(), c.ClientIP(), c.Request.UserAgent()
		hello, seen := helloFor(c.Request)
		login, device := peekLogin(c), deviceOf(c)
		client := hash12(ip + "|" + hello.FP)
		keys := []string{riskKey("client", client), riskKey("ip", ip), riskKey("fp", hello.FP), riskKey("login", hash12(login)), riskKey("known", device)}
		vals, err := a.redis.MGet(ctx, keys...).Result()
		if err != nil {
			fail(c, 503, "Authentication service unavailable")
			return
		}
		count := func(i int) int {
			s, _ := vals[i].(string)
			n, _ := strconv.Atoi(s)
			return n
		}
		clientFails, ipFails, fpFails, loginFails := count(0), count(1), count(2), count(3)
		if !seen {
			fpFails = 0 // without TLS every client shares the blank fingerprint
		}
		if login == "" {
			loginFails = 0
		}
		event := RiskEvent{At: time.Now().UTC(), Action: action, IP: ip, Device: deviceName(agent)}
		record := func(decision string) {
			event.Decision = decision
			a.logRisk(ctx, c, login, event)
		}
		if clientFails >= riskLockAt {
			ttl, _ := a.redis.TTL(ctx, keys[0]).Result()
			event.Level, event.Reasons = "high", []string{fmt.Sprintf("%d wrong tries from this device and network", clientFails)}
			record("locked")
			a.strike(c, strikeLocked, "another "+action+" while locked after wrong tries")
			c.Header("Retry-After", strconv.Itoa(max(60, int(ttl.Seconds()))))
			fail(c, 429, fmt.Sprintf("Too many wrong tries from this device. It is locked for %d minutes; you can reset your password by email meanwhile.", max(1, int(ttl.Round(time.Minute).Minutes()))))
			return
		}
		score, reasons := 0, []string{}
		add := func(points int, why string) { score += points; reasons = append(reasons, why) }
		lower := strings.ToLower(agent)
		switch {
		case agent == "":
			add(40, "no browser name")
		case toolAgent.MatchString(lower):
			add(45, "a script, not a browser")
		}
		if c.GetHeader("Accept-Language") == "" {
			add(10, "no language")
		}
		if browserAgent.MatchString(agent) && c.GetHeader("Sec-Fetch-Mode") == "" {
			add(15, "a browser's name without a browser's headers")
		}
		if seen {
			if chromium(agent) && !hello.GREASE {
				add(35, "says Chrome but its secure connection is not Chrome's")
			}
			if !hello.ALPN {
				add(10, "secure connection without ALPN")
			}
			if hello.Exts < 6 {
				add(15, "bare secure connection")
			}
			if !hello.TLS13 {
				add(10, "old TLS")
			}
		}
		switch {
		case ipFails >= 10:
			add(25, fmt.Sprintf("%d wrong tries from this network in the last hour", ipFails))
		case ipFails >= 3:
			add(10, fmt.Sprintf("%d wrong tries from this network in the last hour", ipFails))
		}
		switch {
		case fpFails >= 30:
			add(40, fmt.Sprintf("%d wrong tries from this kind of client in the last hour", fpFails))
		case fpFails >= 10:
			add(20, fmt.Sprintf("%d wrong tries from this kind of client in the last hour", fpFails))
		}
		switch {
		case loginFails >= 10:
			add(30, fmt.Sprintf("%d wrong tries on this login in 15 minutes", loginFails))
		case loginFails >= 3:
			add(15, fmt.Sprintf("%d wrong tries on this login in 15 minutes", loginFails))
		}
		if clientFails >= 2 {
			add(10, fmt.Sprintf("%d wrong tries from this device", clientFails))
		}
		if device != "" && vals[4] != nil {
			score, reasons = max(0, score-25), append(reasons, "a device that signed in here before")
		}
		event.Score, event.Reasons, event.Level = score, reasons, "low"
		switch {
		case score >= riskHigh:
			event.Level = "high"
			record("dropped")
			a.strike(c, strikeDropped, action+" dropped by the risk check: "+strings.Join(reasons, ", "))
			c.Header("Connection", "close")
			c.AbortWithStatusJSON(403, gin.H{"error": "This sign-in was stopped by the safety check. Use a current browser on your own device, or try again later."})
			return
		case score >= riskMedium:
			event.Level = "medium"
			if !a.proofOK(ctx, c.GetHeader("X-Risk-Proof"), client) {
				ch, e := a.newChallenge(ctx, client, score)
				if e != nil {
					fail(c, 503, "Authentication service unavailable")
					return
				}
				record("challenged")
				c.AbortWithStatusJSON(428, gin.H{"error": "Checking that this is a person signing in…", "challenge": ch})
				return
			}
			event.Reasons = append(event.Reasons, "passed the check")
		}
		c.Next()
		a.riskOutcome(ctx, c, keys, seen, login, device, event, record)
	}
}

// riskOutcome counts a wrong try (401, 422 or 410: a password, code or M-Pin that was not right) on the client, its
// address, its fingerprint and the login; a success clears the client's count and remembers the device.
func (a *App) riskOutcome(ctx context.Context, c *gin.Context, keys []string, seen bool, login, device string, event RiskEvent, record func(string)) {
	status := c.Writer.Status()
	switch {
	case status == 401 || status == 422 || status == 410:
		// The client's count rests a full 15 minutes from its last wrong try; the wider ones count in windows.
		a.countFail(ctx, keys[0])
		_, _ = a.bump(ctx, keys[1], riskWideTTL)
		if seen {
			_, _ = a.bump(ctx, keys[2], riskWideTTL)
		}
		if login != "" {
			_, _ = a.bump(ctx, keys[3], failWindow)
		}
		record("wrong")
	case status < 300:
		pipe := a.redis.TxPipeline()
		pipe.Del(ctx, keys[0])
		if device != "" && c.Request.URL.Path != "/api/auth/otp" {
			pipe.Set(ctx, keys[4], 1, knownTTL)
		}
		_, _ = pipe.Exec(ctx)
		if event.Level != "low" || c.Request.URL.Path != "/api/auth/otp" {
			record(map[bool]string{true: "signed in", false: "went through"}[c.Request.URL.Path == "/api/auth/login" || c.Request.URL.Path == "/api/auth/mpin" || asDesktop(c.Request.URL.Path) == "/api/desktop/login"])
		}
	}
}

// riskChallenge is a proof of work: a nonce whose SHA-256 with the salt starts with Bits zero bits. The app finds one
// in a fraction of a second; checking it takes one hash.
type riskChallenge struct {
	ID   string `json:"id"`
	Salt string `json:"salt"`
	Bits int    `json:"bits"`
}

func (a *App) newChallenge(ctx context.Context, client string, score int) (riskChallenge, error) {
	ch := riskChallenge{ID: randomToken()[:32], Salt: randomToken()[:32], Bits: 16}
	if score >= (riskMedium+riskHigh)/2 {
		ch.Bits = 18
	}
	err := a.redis.Set(ctx, riskKey("proof", ch.ID), client+"|"+ch.Salt+"|"+strconv.Itoa(ch.Bits), proofTTL).Err()
	return ch, err
}

// proofOK checks X-Risk-Proof (<challenge ID>:<nonce>) once: the challenge must be this client's, unused and solved.
func (a *App) proofOK(ctx context.Context, proof, client string) bool {
	id, nonce, found := strings.Cut(proof, ":")
	if !found || len(id) != 32 || nonce == "" || len(nonce) > 20 {
		return false
	}
	key := riskKey("proof", id)
	stored, err := a.redis.Get(ctx, key).Result()
	if err != nil {
		return false
	}
	// Only the call that removes it may use it, so one proof never passes twice.
	if n, e := a.redis.Del(ctx, key).Result(); e != nil || n != 1 {
		return false
	}
	parts := strings.Split(stored, "|")
	if len(parts) != 3 || parts[0] != client {
		return false
	}
	need, _ := strconv.Atoi(parts[2])
	sum := sha256.Sum256([]byte(parts[1] + nonce))
	return zeroBits(sum[:]) >= need
}

func zeroBits(b []byte) int {
	n := 0
	for _, x := range b {
		if x != 0 {
			return n + bits.LeadingZeros8(x)
		}
		n += 8
	}
	return n
}

// logRisk keeps a decision for the account of the login it names; a call naming none (an M-Pin sign-in) is kept for
// the account it signed in to, once known.
func (a *App) logRisk(ctx context.Context, c *gin.Context, login string, e RiskEvent) {
	if login == "" {
		if u, ok := c.Get("user"); ok {
			login = u.(User).Email
		}
	}
	if login == "" {
		return
	}
	e.At = e.At.Truncate(time.Millisecond)
	doc := signInDoc{ID: uuid.NewString(), Login: loginHash(login), RiskEvent: e}
	// Written apart from the request, so a dropped sign-in is not held while it is kept and a slow database never fails one.
	a.spawn("sign-in log", func() {
		wctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if _, err := a.db.Collection("signins").InsertOne(wctx, doc); err != nil {
			log.Printf("sign-in log: %v", err)
		}
	})
}

// signInSafety: GET /account/safety, the latest decisions on signing in to this account, by its email and username,
// newest first, and whether wrong tries count against it now.
func (a *App) signInSafety(c *gin.Context) {
	u, ctx := actor(c), c.Request.Context()
	logins := []string{u.Email}
	if u.Username != "" {
		logins = append(logins, u.Username)
	}
	hashes := make([]string, 0, len(logins))
	wrong := 0
	for _, login := range logins {
		hashes = append(hashes, loginHash(login))
		if n, e := a.redis.Get(ctx, riskKey("login", hash12(login))).Int(); e == nil {
			wrong += n
		} else if e != redis.Nil {
			log.Printf("sign-in safety: reading wrong tries: %v", e)
		}
	}
	cur, err := a.db.Collection("signins").Find(ctx, bson.M{"lk": bson.M{"$in": hashes}}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(riskLogLen).SetProjection(bson.M{"_id": 0, "lk": 0}))
	if err != nil {
		dbError(c, err)
		return
	}
	events := []RiskEvent{}
	if err = cur.All(ctx, &events); err != nil {
		dbError(c, err)
		return
	}
	if events == nil {
		events = []RiskEvent{}
	}
	ok(c, 200, fmt.Sprintf("%d sign-in decisions", len(events)), gin.H{"events": events, "wrongNow": wrong, "medium": riskMedium, "high": riskHigh, "lockAt": riskLockAt})
}
