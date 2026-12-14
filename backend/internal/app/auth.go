package app

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"golang.org/x/crypto/bcrypt"
	"log"
	"maps"
	"math"
	"net/http"
	"net/mail"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"
)

const (
	sessionTTL = 8 * time.Hour
	// A hash of no password: checking it takes as long as a real one, so a wrong name answers no faster.
	dummyHash = "$2a$12$R9h/cIPz0gi.URNNX3kh2OPST9/PgBkqquzi.Ss7KIUgO2t0jWMUW"
	// Wrong passwords for one login from one address before it rests for failWindow; maxAccountFails from every
	// address together, so guessing from many addresses at once stops too (the emailed reset and M-Pins still work).
	maxFails        = 10
	maxAccountFails = 50
	failWindow      = 15 * time.Minute
)

// limitScript counts one more in a window and gives the counter its end in the same step, so no counter can
// outlive its window; one left without an end (by a crash between two separate calls, before) gets one now.
var limitScript = redis.NewScript(`local n=redis.call('INCR',KEYS[1]); if redis.call('TTL',KEYS[1])<0 then redis.call('EXPIRE',KEYS[1],ARGV[1]) end; return n`)

// swapScript replaces a value only while it is still the one read, keeping its expiry: a session's last-seen update,
// written from an earlier read, never brings back the company a switch moved that session out of meanwhile.
var swapScript = redis.NewScript(`if redis.call('GET',KEYS[1])==ARGV[1] then return redis.call('SET',KEYS[1],ARGV[2],'KEEPTTL') end return false`)

// bump counts one more on a counter that ends window after its first count (a day's codes, a link's orders today).
func (a *App) bump(ctx context.Context, key string, window time.Duration) (int64, error) {
	return limitScript.Run(ctx, a.redis, []string{key}, int(window.Seconds())).Int64()
}

var slugPattern = regexp.MustCompile(`^[a-z0-9]+(?:-[a-z0-9]+)*$`)

// A username has no @, so it can never read as someone's email at sign-in.
var usernamePattern = regexp.MustCompile(`^[a-z0-9][a-z0-9._-]{2,29}$`)

const usernameRule = "A username is 3–30 letters, numbers, dots, hyphens or underscores, starting with a letter or number"

func randomToken() string {
	b := make([]byte, 32)
	if _, err := rand.Read(b); err != nil {
		panic(err)
	}
	return hex.EncodeToString(b)
}
func sessionKey(token string) string {
	sum := sha256.Sum256([]byte(token))
	return "annexprime:session:" + hex.EncodeToString(sum[:])
}
func isAllowedEmailDomain(domain string) bool {
	d := strings.ToLower(strings.TrimSpace(domain))
	if d == "" {
		return false
	}
	// Annex ecosystem
	if d == "anxme.in" || strings.HasSuffix(d, ".anxme.in") {
		return true
	}
	// Google / Gmail
	if d == "gmail.com" || d == "googlemail.com" || d == "google.com" {
		return true
	}
	// Yahoo
	if d == "yahoo.com" || d == "ymail.com" || strings.HasPrefix(d, "yahoo.") || strings.HasSuffix(d, ".yahoo.com") {
		return true
	}
	// Microsoft (Outlook, Hotmail, Live, MSN)
	if d == "outlook.com" || d == "hotmail.com" || d == "live.com" || d == "msn.com" || d == "microsoft.com" ||
		strings.HasPrefix(d, "outlook.") || strings.HasPrefix(d, "hotmail.") || strings.HasPrefix(d, "live.") {
		return true
	}
	// Common trusted providers
	if d == "icloud.com" || d == "me.com" || d == "mac.com" ||
		d == "zoho.com" || d == "zoho.in" ||
		d == "proton.me" || d == "protonmail.com" {
		return true
	}
	return false
}

func validEmail(email string) bool {
	a, err := mail.ParseAddress(email)
	if err != nil || a.Address != email || len(email) > 254 {
		return false
	}
	parts := strings.Split(email, "@")
	if len(parts) != 2 {
		return false
	}
	return isAllowedEmailDomain(parts[1])
}
func validPassword(p string) bool { return len(p) >= 8 && len(p) <= 72 }
func (a *App) rateLimit(scope string, max int, duration time.Duration) gin.HandlerFunc {
	return func(c *gin.Context) {
		identity := c.ClientIP()
		if s, ok := c.Get("session"); ok {
			v := s.(Session)
			identity = v.TenantID + ":" + v.UserID
		}
		key := fmt.Sprintf("annexprime:limit:%s:%s:%d", scope, identity, time.Now().Unix()/int64(duration.Seconds()))
		n, err := limitScript.Run(c.Request.Context(), a.redis, []string{key}, int(duration.Seconds())).Int64()
		if err != nil {
			fail(c, 503, "Authentication service unavailable")
			return
		}
		if a.overLimit(c, scope, n, max, duration) {
			return
		}
		c.Next()
	}
}

// overLimit answers 429 to the request that made count n of a window allowing max.
func (a *App) overLimit(c *gin.Context, scope string, n int64, max int, duration time.Duration) bool {
	if n <= int64(max) {
		return false
	}
	// Past the limit once is a suspicious point or three; three times past it is a flood, which blocks the browser.
	switch n {
	case int64(max) + 1:
		a.strike(c, strikeFlood, "past the "+scope+" rate limit")
	case 3 * int64(max):
		a.strike(c, strikeFloodBig, "three times past the "+scope+" rate limit")
	}
	c.Header("Retry-After", fmt.Sprint(int(duration.Seconds())))
	fail(c, 429, "Too many requests. Please try again later.")
	return true
}

// localRateLimit is rateLimit counted in this process instead of Redis across 64 sharded buckets, for the limit
// every signed-in request passes (240 a minute a person). Sharding keeps 10k concurrent requests off one lock.
func (a *App) localRateLimit(scope string, max int, duration time.Duration) gin.HandlerFunc {
	type shard struct {
		mu     sync.Mutex
		window int64
		counts map[string]int64
	}
	var shards [hotShards]shard
	for i := range shards {
		shards[i].counts = map[string]int64{}
	}
	durSec := int64(duration.Seconds())
	return func(c *gin.Context) {
		identity := c.ClientIP()
		if s, ok := c.Get("session"); ok {
			v := s.(Session)
			identity = v.TenantID + ":" + v.UserID
		}
		w := time.Now().Unix() / durSec
		sh := &shards[hotShardIdx(identity)]
		sh.mu.Lock()
		if w != sh.window {
			sh.window = w
			clear(sh.counts)
		}
		sh.counts[identity]++
		n := sh.counts[identity]
		sh.mu.Unlock()
		if a.overLimit(c, scope, n, max, duration) {
			return
		}
		c.Next()
	}
}

// failKey counts wrong passwords for one login from a client address, so an attacker guessing passwords
// locks only themselves out without denying access to the legitimate user.
func failKey(ip, login string) string {
	sum := sha256.Sum256([]byte(ip + "\x00" + login))
	return "annexprime:login-fails:" + hex.EncodeToString(sum[:])
}
func (a *App) lockedOut(ctx context.Context, key string) bool {
	n, err := a.redis.Get(ctx, key).Int64()
	return err == nil && n >= maxFails
}

// accountFailKey counts wrong passwords for one account from every address.
func accountFailKey(userID string) string { return "annexprime:login-fails-account:" + userID }

// accountLocked: so many wrong passwords for the account lately, from all addresses, that it rests.
func (a *App) accountLocked(ctx context.Context, userID string) bool {
	n, err := a.redis.Get(ctx, accountFailKey(userID)).Int64()
	return err == nil && n >= maxAccountFails
}
func (a *App) countFail(ctx context.Context, key string) {
	pipe := a.redis.TxPipeline()
	pipe.Incr(ctx, key)
	pipe.Expire(ctx, key, failWindow)
	if _, err := pipe.Exec(ctx); err != nil {
		log.Printf("counting a wrong password failed: %v", err)
	}
}

// sessionToken is the session a request carries: its cookie, else a bearer token (header, or ?token= for a GET stream).
func sessionToken(c *gin.Context) (token string, bearer bool) {
	token, err := c.Cookie("annexprime_session")
	if err != nil || len(token) != 64 {
		auth := c.GetHeader("Authorization")
		if strings.HasPrefix(strings.ToLower(auth), "bearer ") {
			token, bearer = strings.TrimSpace(auth[7:]), true
		} else if c.Request.Method == "GET" && streaming(c.Request.URL.Path) {
			if q := c.Query("token"); len(q) == 64 {
				token = q
			}
		}
	}
	return token, bearer
}

// prefetched is the session blockedDevice read with its own keys, in the same Redis call; raw nil: no such session.
type prefetched struct {
	key string
	raw []byte
}

func (a *App) authenticate(c *gin.Context) {
	token, isBearer := sessionToken(c)
	if len(token) != 64 {
		fail(c, 401, "Please sign in")
		return
	}
	key := sessionKey(token)
	var data []byte
	var err error
	if p, ok := c.Get("prefetched"); ok && p.(prefetched).key == key {
		if data = p.(prefetched).raw; data == nil {
			err = redis.Nil
		}
	} else {
		data, err = a.redis.Get(c.Request.Context(), key).Bytes()
	}
	var s Session
	// Only a session that is gone signs the person out (401: the app goes to sign-in). Redis slow or down answers 503,
	// which the app tries again: under load a timeout here used to sign out everyone it touched.
	if err != nil && !errors.Is(err, redis.Nil) {
		c.Header("Retry-After", "2")
		fail(c, 503, "The server is busy; trying again")
		return
	}
	if err != nil || json.Unmarshal(data, &s) != nil {
		fail(c, 401, "Session expired. Please sign in.")
		return
	}
	// A session works on the address it was made on: the app's or the master console's (master.go).
	if !a.sessionFits(c, s) {
		fail(c, 401, "Please sign in")
		return
	}
	// Last seen, for the devices list: once a minute is close enough and spares Redis a write per request. Only
	// over the session as read: requests running alongside a company switch would otherwise switch it back.
	if time.Since(s.Seen) > time.Minute {
		s.Seen, s.IP = time.Now().UTC(), c.ClientIP()
		if seen, e := json.Marshal(s); e == nil {
			prev := append([]byte(nil), data...)
			k := key
			a.hotSessions.forget(k)
			a.spawn("session seen", func() {
				ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
				defer cancel()
				_ = swapScript.Run(ctx, a.redis, []string{k}, prev, seen).Err()
			})
		}
	}
	// The session works in the account's own company or one of its firms (see firms.go). The person comes from
	// Redis for a few seconds after each read (activeUser), so most requests make no MongoDB read for it.
	u, err := a.activeUser(c.Request.Context(), s.UserID, s.TenantID)
	if errors.Is(err, docdb.ErrNoDocuments) {
		fail(c, 401, "Account unavailable")
		return
	}
	if err != nil {
		c.Header("Retry-After", "2")
		fail(c, 503, "The server is busy; trying again")
		return
	}
	if !isBearer && c.Request.Method != "GET" && subtle.ConstantTimeCompare([]byte(c.GetHeader("X-CSRF-Token")), []byte(s.CSRF)) != 1 {
		a.strike(c, strikeCSRF, "a change without the session's security token")
		fail(c, 403, "Invalid security token")
		return
	}
	// A tab names the firm it shows; after a switch in another tab it must reload, or it would save into the other firm.
	// Signing out works from any tab.
	if firm := c.GetHeader("X-Firm"); firm != "" && firm != s.TenantID && c.FullPath() != "/api/auth/logout" {
		fail(c, 412, "You switched to another firm in another tab. This page reloads to show it.")
		return
	}
	c.Set("session", s)
	c.Set("sessionKey", key)
	c.Set("user", u)
	c.Next()
}

// newSession signs in to company; home: what it signed in with proves the account (its password, or the registered
// company's M-Pin; see firms.go). The account remembers it as the company to start in next time.
func (a *App) newSession(c *gin.Context, u User, company Company, home bool) {
	token := randomToken()
	now := time.Now().UTC()
	s := Session{UserID: u.ID, TenantID: company.ID, CSRF: randomToken(), Device: a.deviceID(c), Agent: c.Request.UserAgent(), IP: c.ClientIP(), At: now, Seen: now, Home: home, Master: a.onMaster(c)}
	if len(s.Agent) > 300 {
		s.Agent = s.Agent[:300]
	}
	data, _ := json.Marshal(s)
	pipe := a.redis.TxPipeline()
	pipe.Set(c.Request.Context(), sessionKey(token), data, sessionTTL)
	pipe.SAdd(c.Request.Context(), userSessionsKey(u.ID), sessionKey(token))
	pipe.Expire(c.Request.Context(), userSessionsKey(u.ID), sessionTTL)
	// Signing in to master took the password and the emailed code just now: the root console opens without asking
	// the password again, until it locks (root.go).
	if s.Master && u.Root {
		pipe.Set(c.Request.Context(), a.rootUnlockFor(sessionKey(token)), now.Unix(), rootUnlockIdle)
	}
	if _, err := pipe.Exec(c.Request.Context()); err != nil {
		fail(c, 503, "Cannot start a session; try signing in again")
		return
	}
	// A private company is open on one device at a time (privacy.go).
	if company.Private {
		a.privateSignedIn(c.Request.Context(), u, company, sessionKey(token), s)
	}
	c.Set("session", s)
	c.Set("user", u)
	if err := a.auditChange(c.Request.Context(), c, "signed in", "users", u.ID, u.Name+" signed in on "+deviceName(s.Agent), nil, map[string]any{"userId": u.ID, "email": u.Email, "role": u.Role, "companyId": company.ID}); err != nil {
		_ = a.redis.Del(c.Request.Context(), sessionKey(token)).Err()
		dbError(c, err)
		return
	}
	// resume (set by login): the company worked in last, which the password does not open but this device keeps an
	// M-Pin for. The app asks for it at once, so signing in comes back to it; it stays the company to start in until then.
	resume := c.GetString("resume")
	if u.Role == "owner" && u.LastFirm != company.ID && resume == "" && !company.Private {
		if _, err := a.db.Collection("users").UpdateOne(c.Request.Context(), bson.M{"_id": u.ID}, bson.M{"$set": bson.M{"last_tid": company.ID}}); err != nil {
			log.Printf("sign-in: could not remember the company of %s: %v", u.ID, err)
		}
		a.forgetUser(c.Request.Context(), u.ID)
	}
	c.SetSameSite(http.SameSiteStrictMode)
	c.SetCookie("annexprime_session", token, int(sessionTTL.Seconds()), "/api", "", a.cfg.SecureCookies, true)
	message := "Welcome, " + u.Name
	if company.ID != u.TenantID {
		message += " · working in " + company.Name
	}
	reply := gin.H{"message": message, "user": u, "company": company, "csrfToken": s.CSRF, "root": a.isRoot(u), "firms": a.firmList(c.Request.Context(), u, s), "access": a.accessReply(c.Request.Context(), company.ID)}
	if resume != "" {
		reply["resume"] = resume
	}
	c.JSON(200, reply)
}
func userSessionsKey(userID string) string { return "annexprime:user-sessions:" + userID }

// endSessions signs a user out everywhere but the session keep (blank: everywhere), after a password change.
// Everywhere takes in the computers they signed in to AnnexOne Desktop (printer.go).
func (a *App) endSessions(ctx context.Context, userID, keep string) error {
	if keep == "" {
		if err := a.endPrinters(ctx, userID); err != nil {
			log.Printf("signing out the printers of %s failed: %v", userID, err)
		}
	}
	keys, err := a.redis.SMembers(ctx, userSessionsKey(userID)).Result()
	if err != nil {
		return err
	}
	keys = slices.DeleteFunc(keys, func(k string) bool { return k == keep })
	if keep == "" {
		keys = append(keys, userSessionsKey(userID))
	} else if len(keys) > 0 {
		if err = a.redis.SRem(ctx, userSessionsKey(userID), keys).Err(); err != nil {
			return err
		}
	}
	if len(keys) == 0 {
		return nil
	}
	a.hotSessions.forget(keys...)
	return a.redis.Del(ctx, keys...).Err()
}
func (a *App) register(c *gin.Context) {
	var in struct {
		Company      string `json:"company"`
		Slug         string `json:"slug"`
		BusinessType string `json:"businessType"`
		Industry     string    `json:"industry"` // industry.go; blank from clients before industries
		WorksIn      string    `json:"worksIn"`  // jewellery: gold or silver
		CountBy      string    `json:"countBy"`  // General only: g, kg or pcs; blank: the industry's
		GST          *GSTSetup `json:"gst"`
		Phone        string `json:"phone"`
		Address      string `json:"address"`
		City         string `json:"city"`
		State        string `json:"state"`
		Pincode      string `json:"pincode"`
		GSTIN        string `json:"gstin"`
		PAN          string `json:"pan"`
		Name         string `json:"name"`
		Username     string `json:"username"`
		Email        string `json:"email"`
		Password     string `json:"password"`
		OTP          string `json:"otp"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid registration", err)
		return
	}
	in.Username = strings.ToLower(strings.TrimSpace(in.Username))
	company, msg := cleanCompany(Company{Name: in.Company, BusinessType: in.BusinessType, Email: in.Email, Phone: in.Phone, Address: in.Address, City: in.City, State: in.State, Pincode: in.Pincode, GSTIN: in.GSTIN, PAN: in.PAN})
	company.Slug = strings.ToLower(strings.TrimSpace(in.Slug))
	bornMigrated(&company)
	in.Name = titleWords(in.Name)
	if msg == "" {
		msg = startIndustry(&company, in.Industry, in.WorksIn, in.CountBy, in.GST)
	}
	switch {
	case msg != "":
		fail(c, 400, msg)
	case company.Settings == nil:
		fail(c, 400, "Choose what the business works in: gold, silver or general")
	case len(company.Slug) < 3 || len(company.Slug) > 50 || !slugPattern.MatchString(company.Slug):
		fail(c, 400, "Company ID must be 3–50 lowercase letters, numbers and single hyphens")
	case len(in.Name) < 2 || len(in.Name) > 100:
		fail(c, 400, "Your name must be 2–100 characters")
	case !usernamePattern.MatchString(in.Username):
		fail(c, 400, usernameRule)
	case !validPassword(in.Password):
		fail(c, 400, "Password must be 8–72 characters")
	default:
		// Refused before the emailed code is spent, so going back to change it keeps the code.
		if words, err := a.taken(c.Request.Context(), in.Username, company.Slug, company.GSTIN); err != nil {
			dbError(c, err)
			return
		} else if words != "" {
			fail(c, 409, words)
			return
		}
		if err := a.checkOTP(c.Request.Context(), "register", company.Email, in.OTP); err != nil {
			operationError(c, err)
			return
		}
		a.createCompany(c, company, in.Name, in.Username, in.Password)
	}
}

// taken says which of a new company's details another account holds, so people hear it before a code
// is emailed or spent; the unique indexes stay the final word. Email stays out of it: telling who has an
// account takes the code sent to that address.
func (a *App) taken(ctx context.Context, username, slug, gstin string) (string, error) {
	if username != "" {
		for _, col := range []string{"users", "companies"} {
			if n, err := a.db.Collection(col).CountDocuments(ctx, bson.M{"uname": username}); err != nil {
				return "", err
			} else if n > 0 {
				return takenWords["uname"], nil
			}
		}
	}
	for _, t := range []struct{ collection, field, value string }{{"companies", "slug", slug}, {"companies", "gstin", gstin}} {
		if t.value == "" {
			continue
		}
		if n, err := a.db.Collection(t.collection).CountDocuments(ctx, bson.M{t.field: t.value}); err != nil {
			return "", err
		} else if n > 0 {
			return takenWords[t.field], nil
		}
	}
	return "", nil
}

var businessTypes = []string{"Retailer", "Wholesaler", "Manufacturer", "Refiner", "Trader", "Other"}

// generalMetal is the one metal of a business that works in neither gold nor silver: imitation, so no touch or fine.
const generalMetal = "General"

// worksInSettings is a new company's settings from what it works in: that one metal only, with no metal switch;
// nil for anything else. General is counted by countBy: weight in g (blank) or kg, or pieces (pcs).
func worksInSettings(worksIn, countBy string) *Settings {
	m := map[string]MetalSetting{
		"gold":    {Name: "Gold", Type: "precious", Unit: "g", Decimals: 3},
		"silver":  {Name: "Silver", Type: "precious", Unit: "g", Decimals: 3},
		"general": {Name: generalMetal, Type: "imitation", Unit: "g", Decimals: 3},
	}[worksIn]
	if m.Name == "" {
		return nil
	}
	if worksIn == "general" {
		switch countBy {
		case "kg":
			m.Unit = "kg"
		case "pcs":
			m.Qty = "pcs"
		}
	}
	return &Settings{Metal: Metal(m.Name), OneMetal: true, WeightDecimals: 3, LowStockMail: true, MailTo: []string{}, Metals: []MetalSetting{m}}
}

// cleanCompany tidies and checks the business details; the message says what to fix.
func cleanCompany(in Company) (Company, string) {
	in.Name, in.City = titleWords(in.Name), titleWords(in.City)
	in.State, _ = stateOf(titleWords(in.State))
	in.Email, in.Phone, in.Address, in.Pincode = strings.ToLower(strings.TrimSpace(in.Email)), strings.TrimSpace(in.Phone), strings.TrimSpace(in.Address), strings.TrimSpace(in.Pincode)
	in.GSTIN, in.PAN = strings.ToUpper(strings.TrimSpace(in.GSTIN)), strings.ToUpper(strings.TrimSpace(in.PAN))
	switch {
	case len(in.Name) < 2 || len(in.Name) > 100:
		return in, "Business name must be 2–100 characters"
	case !slices.Contains(businessTypes, in.BusinessType):
		return in, "Choose a business type"
	case !validEmail(in.Email):
		return in, "Enter a valid business email"
	case !validPhone(in.Phone):
		return in, "Enter a valid business phone number"
	case len(in.Address) < 5 || len(in.Address) > 500:
		return in, "Enter the business address (5–500 characters)"
	case len(in.City) < 2 || len(in.City) > 80 || len(in.State) < 2 || len(in.State) > 80:
		return in, "Enter the city and state"
	case !slices.Contains(indianStates, in.State):
		return in, "Choose the state from the list of states"
	case !pincodePattern.MatchString(in.Pincode):
		return in, "Enter a 6-digit PIN code"
	case !validGSTIN(in.GSTIN):
		return in, "Enter a valid 15-character GSTIN, or leave it blank"
	case !validPAN(in.PAN):
		return in, "Enter a valid 10-character PAN, or leave it blank"
	}
	return in, ""
}
func (a *App) createCompany(c *gin.Context, company Company, name, username, password string) {
	hash, err := bcrypt.GenerateFromPassword([]byte(password), 12)
	if err != nil {
		fail(c, 500, "Unable to secure password")
		return
	}
	company.ID, company.Username, company.Currency, company.CreatedAt = uuid.NewString(), username, "INR", time.Now().UTC()
	u := User{ID: uuid.NewString(), TenantID: company.ID, Name: name, Username: username, Email: company.Email, PasswordHash: string(hash), Role: "owner", Active: true, CreatedAt: time.Now().UTC()}
	c.Set("session", Session{UserID: u.ID, TenantID: u.TenantID})
	c.Set("user", u)
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		// The unique index covers registered companies; a firm may carry its owner's email, never someone else's.
		if n, e := a.db.Collection("companies").CountDocuments(ctx, bson.M{"email": company.Email}); e != nil {
			return e
		} else if n > 0 {
			return businessError(takenWords["email"])
		}
		if _, e := a.db.Collection("companies").InsertOne(ctx, company); e != nil {
			return e
		}
		if _, e := a.db.Collection("users").InsertOne(ctx, u); e != nil {
			return e
		}
		if e := a.auditChange(ctx, c, "created company", "companies", company.ID, company.Name, nil, company); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "created owner", "users", u.ID, u.Name, nil, u)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.claimed(c.Request.Context(), company)
	a.linkAnnexUserByPhone(c.Request.Context(), company, u.Username)
	_ = a.ensureSelfEmployee(c.Request.Context(), company.ID)
	// The first owner signed up with ROOT_EMAIL becomes the server's one root account.
	if a.claimRoot(c.Request.Context()) == u.ID {
		u.Root = true
		c.Set("user", u)
	}
	a.newSession(c, u, company, true)
}

// syncCompanyUsernames copies each owner's primary username onto their primary company where missing.
func (a *App) syncCompanyUsernames(ctx context.Context) {
	// Only the companies without one: an update for every owner made start-up take a minute with 40,000 companies.
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"$or": bson.A{bson.M{"uname": ""}, bson.M{"uname": bson.M{"$exists": false}}}}, options.Find().SetProjection(bson.M{"_id": 1}))
	if err != nil {
		return
	}
	var bare []Company
	if cur.All(ctx, &bare) != nil || len(bare) == 0 {
		return
	}
	ids := make([]string, 0, len(bare))
	for _, co := range bare {
		ids = append(ids, co.ID)
	}
	cur, err = a.db.Collection("users").Find(ctx, bson.M{"tid": bson.M{"$in": ids}, "role": "owner", "uname": bson.M{"$gt": ""}, "active": true}, options.Find().SetProjection(bson.M{"tid": 1, "uname": 1}))
	if err != nil {
		return
	}
	var owners []User
	if cur.All(ctx, &owners) != nil {
		return
	}
	for _, u := range owners {
		_, _ = a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": u.TenantID, "$or": bson.A{bson.M{"uname": ""}, bson.M{"uname": bson.M{"$exists": false}}}}, bson.M{"$set": bson.M{"uname": u.Username}})
	}
}

// findLoginTarget resolves an email or username (account username OR firm username) into the active User,
// its Company, and targetedCompanyID (non-empty when a specific company username was used).
func (a *App) findLoginTarget(ctx context.Context, login string) (User, Company, string, error) {
	var u User
	var company Company
	login = strings.ToLower(strings.TrimSpace(login))
	if err := a.db.Collection("users").FindOne(ctx, bson.M{"$or": bson.A{bson.M{"email": login}, bson.M{"uname": login}}, "active": true}).Decode(&u); err == nil {
		if err = a.readCompany(ctx, u.TenantID, &company); err != nil {
			return u, company, "", err
		}
		target := ""
		if u.Username == login && !strings.Contains(login, "@") {
			target = u.TenantID
		}
		return u, company, target, nil
	} else if !errors.Is(err, docdb.ErrNoDocuments) {
		return u, company, "", err
	}
	if !strings.Contains(login, "@") && login != "" {
		if err := a.db.Collection("companies").FindOne(ctx, bson.M{"uname": login}).Decode(&company); err != nil {
			return u, company, "", err
		}
		ownerFilter := bson.M{"$or": bson.A{bson.M{"_id": company.Owner}, bson.M{"tid": company.ID}, bson.M{"firms": company.ID}}, "role": "owner", "active": true}
		if company.Owner == "" {
			ownerFilter = bson.M{"$or": bson.A{bson.M{"tid": company.ID}, bson.M{"firms": company.ID}}, "role": "owner", "active": true}
		}
		if err := a.db.Collection("users").FindOne(ctx, ownerFilter).Decode(&u); err != nil {
			return u, company, "", err
		}
		return u, company, company.ID, nil
	}
	return u, company, "", docdb.ErrNoDocuments
}

// findAccount finds an active user by email or username (including firm usernames).
func (a *App) findAccount(ctx context.Context, login string) (User, Company, error) {
	u, company, _, err := a.findLoginTarget(ctx, login)
	return u, company, err
}

// authenticateLogin verifies the password against the targeted company (when logging in by company username)
// or across the owner's distinct-password companies (when logging in by email).
func (a *App) authenticateLogin(ctx context.Context, u User, company Company, targetCompanyID, password string, allowFirms bool) (Company, bool, bool) {
	if targetCompanyID != "" {
		if targetCompanyID == u.TenantID {
			if accountPassword(u, password) {
				return company, true, true
			}
			return company, true, false
		}
		if !allowFirms {
			_ = bcrypt.CompareHashAndPassword([]byte(dummyHash), []byte(password))
			return Company{}, false, false
		}
		if company.ID != targetCompanyID && a.readCompany(ctx, targetCompanyID, &company) != nil {
			return Company{}, false, false
		}
		if company.FirmPassword == "" {
			_ = bcrypt.CompareHashAndPassword([]byte(dummyHash), []byte(password))
			return company, false, false
		}
		return company, false, bcrypt.CompareHashAndPassword([]byte(company.FirmPassword), []byte(password)) == nil
	}
	if accountPassword(u, password) {
		return company, true, true
	}
	if allowFirms {
		if firm, found := a.firmByPassword(ctx, u, password); found {
			return firm, false, true
		}
	}
	return company, false, false
}

func (a *App) login(c *gin.Context) {
	var in struct {
		Login    string `json:"login"`
		Password string `json:"password"`
		Keep     bool   `json:"keep"` // stop the deletion of an account in its lock-in (see account.go)
		Code     string `json:"code"` // the master console's emailed sign-in code (master.go)
	}
	if c.ShouldBindJSON(&in) != nil || len(in.Password) > 72 || in.Password == "" || strings.TrimSpace(in.Login) == "" || len(in.Login) > 254 {
		fail(c, 400, "Enter your email or username, and your password")
		return
	}
	fails := failKey(c.ClientIP(), strings.ToLower(strings.TrimSpace(in.Login)))
	if a.lockedOut(c.Request.Context(), fails) {
		fail(c, 429, "Too many wrong passwords. Try again in 15 minutes, or reset your password.")
		return
	}
	u, company, targetCompanyID, err := a.findLoginTarget(c.Request.Context(), in.Login)
	if err != nil {
		_ = bcrypt.CompareHashAndPassword([]byte(dummyHash), []byte(in.Password))
		a.countFail(c.Request.Context(), fails)
		fail(c, 401, "Email, username or password is incorrect")
		return
	}
	// The account's password opens the company it registered (firms.go); a firm opens with its own unique password
	// or its own username + password (privacy.go), or with its M-Pin on a device. The master console takes the account's password alone.
	if a.accountLocked(c.Request.Context(), u.ID) {
		_ = bcrypt.CompareHashAndPassword([]byte(dummyHash), []byte(in.Password))
		fail(c, 429, "Too many wrong passwords. Try again in 15 minutes, or reset your password.")
		return
	}
	company, home, matched := a.authenticateLogin(c.Request.Context(), u, company, targetCompanyID, in.Password, !a.onMaster(c))
	if !matched {
		a.countFail(c.Request.Context(), fails)
		a.countFail(c.Request.Context(), accountFailKey(u.ID))
		fail(c, 401, "Email, username or password is incorrect")
		return
	}
	// The master console (master.go) signs in the root account alone; anyone else hears what a wrong password hears.
	if a.onMaster(c) && !u.Root {
		a.countFail(c.Request.Context(), fails)
		a.strike(c, strikeRoot, "tried to sign in to the master console without being root")
		fail(c, 401, "Email, username or password is incorrect")
		return
	}
	// The master console's second step: the right password emails a 10-digit code (202, no session yet), and the
	// password with that code signs in. Five wrong codes cancel it; a new one comes once a minute, ten a day.
	if a.onMaster(c) && !a.masterCode(c, u, in.Code) {
		return
	}
	_ = a.redis.Del(c.Request.Context(), fails).Err()
	if !a.privateGate(c, u, company, home, in.Keep) {
		return
	}
	a.finishLogin(c, u, company, home, in.Keep)
}

func (a *App) finishLogin(c *gin.Context, u User, company Company, home, keep bool) {
	// The company left last, when this device keeps an M-Pin for it: the app asks for it next.
	if home && !a.onMaster(c) && u.Role == "owner" && u.LastFirm != "" && u.LastFirm != u.TenantID && slices.Contains(firmIDs(u), u.LastFirm) {
		if _, here := a.devicePins(c.Request.Context(), u.ID, deviceOf(c))[u.LastFirm]; here {
			c.Set("resume", u.LastFirm)
		}
	}
	if !a.lockIn(c, &u, &company, keep) {
		return
	}
	if old, e := c.Cookie("annexprime_session"); e == nil && len(old) == 64 {
		sk := sessionKey(old)
		_ = a.redis.Del(c.Request.Context(), sk).Err()
		_ = a.redis.SRem(c.Request.Context(), userSessionsKey(u.ID), sk).Err()
	}
	a.newSession(c, u, company, home)
}

// resetPassword sets a new password once the emailed code is confirmed, and ends every session of that account.
// It accepts email or username (account or firm username) so secondary companies can reset their own passwords too.
func (a *App) resetPassword(c *gin.Context) {
	var in struct {
		Email    string `json:"email"`
		Login    string `json:"login"`
		OTP      string `json:"otp"`
		Password string `json:"password"`
	}
	login := ""
	if c.ShouldBindJSON(&in) == nil {
		login = strings.ToLower(strings.TrimSpace(cmpOr(in.Login, in.Email)))
	}
	if login == "" || !validPassword(in.Password) {
		fail(c, 400, "Enter your email or username, the code and a new 8–72 character password")
		return
	}
	u, company, targetCompanyID, err := a.findLoginTarget(c.Request.Context(), login)
	if err != nil {
		// Preserve non-enumeration: answer the same as an expired/missing OTP for an existing account.
		fail(c, 400, "The code has expired; ask for a new one")
		return
	}
	if err := a.checkOTP(c.Request.Context(), "reset", u.Email, in.OTP); err != nil {
		operationError(c, err)
		return
	}
	if targetCompanyID == "" {
		targetCompanyID = u.TenantID
	}
	isFirm := targetCompanyID != u.TenantID
	if isFirm {
		if company.FirmPassword != "" && bcrypt.CompareHashAndPassword([]byte(company.FirmPassword), []byte(in.Password)) == nil {
			fail(c, 409, "Choose a new password different from the current password of "+company.Name)
			return
		}
	} else {
		if accountPassword(u, in.Password) {
			fail(c, 409, "Choose a new password different from your current password")
			return
		}
	}
	if a.passwordTaken(c.Request.Context(), u, targetCompanyID, in.Password) {
		fail(c, 409, "Another company on this account already uses this password. Each company needs its own.")
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), 12)
	if err != nil {
		fail(c, 500, "Unable to secure password")
		return
	}
	c.Set("session", Session{UserID: u.ID, TenantID: targetCompanyID})
	c.Set("user", u)
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		if isFirm {
			if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": company.ID}, bson.M{"$set": bson.M{"fpw_h": string(hash)}}); e != nil {
				return e
			}
			return a.auditChange(ctx, c, "reset firm password", "companies", company.ID, u.Name+" reset the password of "+company.Name+" with an email code", map[string]any{"passwordChanged": false}, map[string]any{"passwordChanged": true})
		}
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, "tid": u.TenantID}, bson.M{"$set": bson.M{"pwd_h": string(hash)}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "reset password", "users", u.ID, u.Name+" reset their password with an email code", map[string]any{"passwordChanged": false}, map[string]any{"passwordChanged": true})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.forgetUser(c.Request.Context(), u.ID)
	if err = a.endSessions(c.Request.Context(), u.ID, ""); err != nil {
		log.Printf("password reset: could not end the old sessions of %s: %v", u.ID, err)
	}
	if err = a.dropPins(c.Request.Context(), u.ID, ""); err != nil {
		log.Printf("password reset: could not remove the M-Pins of %s: %v", u.ID, err)
	}
	a.changed(targetCompanyID, "devices", "")
	_ = a.redis.Del(c.Request.Context(), failKey(c.ClientIP(), u.Email), failKey(c.ClientIP(), u.Username), failKey(c.ClientIP(), company.Username), accountFailKey(u.ID)).Err()
	ok(c, 200, "Password changed for "+company.Name+". Sign in with your new password.", nil)
}

// passwordInput is a password change, both steps: the current password and the new one, then also the emailed code.
type passwordInput struct {
	Current  string `json:"current"`
	Password string `json:"password"`
	Code     string `json:"code"`
}

// passwordChange reads and checks a password change, as both steps do: the new password, the main device and the
// current password.
func (a *App) passwordChange(c *gin.Context, in *passwordInput) bool {
	if c.ShouldBindJSON(in) != nil || len(in.Current) > 72 || !validPassword(in.Password) {
		fail(c, 400, "Enter your current password and a new 8–72 character password")
		return false
	}
	if in.Current == in.Password {
		fail(c, 422, "Choose a new password different from your current password")
		return false
	}
	u := actor(c)
	if u.MainDevice != "" && c.MustGet("session").(Session).Device != u.MainDevice {
		fail(c, 403, "Change your password on your main device, or reset it by email from the sign-in page")
		return false
	}
	if bcrypt.CompareHashAndPassword([]byte(a.withHash(c.Request.Context(), u).PasswordHash), []byte(in.Current)) != nil {
		fail(c, 422, "Your current password is not right")
		return false
	}
	if a.passwordTaken(c.Request.Context(), u, u.TenantID, in.Password) {
		fail(c, 409, "Another company on your account already uses this password. Each company needs its own.")
		return false
	}
	return true
}

// passwordCode is step one of a password change: the passwords are right, so a code goes to the account's email.
func (a *App) passwordCode(c *gin.Context) {
	var in passwordInput
	if a.passwordChange(c, &in) {
		a.mailCode(c, "password", actor(c).Email)
	}
}

// changePassword is step two: the passwords again and the emailed code. It replaces the password and signs out the
// other devices, so anyone using the old one is out. A team member's first password is one someone else chose. Once
// there is a main device, only it changes the password: someone who learned the password elsewhere cannot use it
// to throw the owner out. The emailed code means the password alone, learned or guessed, never changes it. The
// emailed reset still works from anywhere.
func (a *App) changePassword(c *gin.Context) {
	var in passwordInput
	if !a.passwordChange(c, &in) {
		return
	}
	u := actor(c)
	if err := a.checkOTP(c.Request.Context(), "password", u.Email, in.Code); err != nil {
		operationError(c, err)
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), 12)
	if err != nil {
		fail(c, 500, "Unable to secure password")
		return
	}
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, "tid": u.TenantID}, bson.M{"$set": bson.M{"pwd_h": string(hash)}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "changed password", "users", u.ID, u.Name+" changed their password", map[string]any{"passwordChanged": false}, map[string]any{"passwordChanged": true})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.forgetUser(c.Request.Context(), u.ID)
	if err = a.endSessions(c.Request.Context(), u.ID, c.GetString("sessionKey")); err != nil {
		log.Printf("password change: could not end the old sessions of %s: %v", u.ID, err)
	}
	// The other devices' M-Pins go with their sessions; this device keeps its own.
	if err = a.dropPins(c.Request.Context(), u.ID, c.MustGet("session").(Session).Device); err != nil {
		log.Printf("password change: could not remove the M-Pins of %s: %v", u.ID, err)
	}
	a.changed(u.TenantID, "devices", "")
	ok(c, 200, "Password changed. Your other devices are signed out.", nil)
}

// updateAccount sets the signed-in person's own username, for accounts made without one. Once set it
// stays: a name given up could be taken by someone else, and invoices sent to it would reach them.
func (a *App) updateAccount(c *gin.Context) {
	var in struct {
		Username string `json:"username"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid account details", err)
		return
	}
	in.Username = strings.ToLower(strings.TrimSpace(in.Username))
	if !usernamePattern.MatchString(in.Username) {
		fail(c, 400, usernameRule)
		return
	}
	before, after := actor(c), actor(c)
	if before.Username != "" {
		fail(c, 409, "A username cannot change once it is set")
		return
	}
	if words, err := a.taken(c.Request.Context(), in.Username, "", ""); err != nil {
		dbError(c, err)
		return
	} else if words != "" {
		fail(c, 409, words)
		return
	}
	after.Username = in.Username
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": before.ID, "tid": before.TenantID}, bson.M{"$set": bson.M{"uname": in.Username}}); e != nil {
			return e
		}
		if before.Role == "owner" {
			if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": before.TenantID}, bson.M{"$set": bson.M{"uname": in.Username}}); e != nil {
				return e
			}
		}
		return a.auditChange(ctx, c, "updated username", "users", before.ID, before.Name, before, after)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.forgetUser(c.Request.Context(), before.ID)
	// A username leads to the company the account registered, whichever firm it is working in.
	var company Company
	if e := a.readCompany(c.Request.Context(), before.TenantID, &company); e == nil {
		a.claimed(c.Request.Context(), company)
		a.linkAnnexUserByPhone(c.Request.Context(), company, after.Username)
	}
	ok(c, 200, "Username saved", after)
}

// updateCompany edits the business details, with the bank account and UPI ID bills carry; the company ID and metal
// balances stay as they are.
func (a *App) updateCompany(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var in Company
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid business details", err)
		return
	}
	in, msg := cleanCompany(in)
	if msg == "" {
		msg = cleanPayTo(&in)
	}
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	var after Company
	oldGSTIN := ""
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Company
		if e := a.readCompany(ctx, tenant(c), &before); e != nil {
			return e
		}
		if in.Email != before.Email {
			if actor(c).Role != "owner" {
				return businessError("Only the company owner can change the business email")
			}
			if e := a.emailFree(ctx, in.Email, actor(c)); e != nil {
				return e
			}
		}
		after, oldGSTIN = before, before.GSTIN
		after.Name, after.BusinessType, after.Email, after.Phone, after.Address, after.City, after.State, after.Pincode, after.GSTIN, after.PAN = in.Name, in.BusinessType, in.Email, in.Phone, in.Address, in.City, in.State, in.Pincode, in.GSTIN, in.PAN
		// The industry may change within what the business works in: jewellery while it has gold or silver, any other
		// while it works in a metal without touch. Blank (a client from before industries) keeps it.
		if in.Industry != "" && in.Industry != before.Industry {
			ind, known := industryByKey(in.Industry)
			if !known {
				return businessError("Choose what kind of business it is from the list")
			}
			if ind.Gold != worksInPrecious(before) {
				return businessError(map[bool]string{true: "Jewellery is for a business that works in gold or silver; this one works in " + string(settingsOf(before).Metal), false: "This business works in gold or silver, so it stays jewellery"}[ind.Gold])
			}
			after.Industry = ind.Key
		}
		after.Bank, after.UPI = in.Bank, in.UPI
		if _, e := a.db.Collection("companies").ReplaceOne(ctx, bson.M{"_id": tenant(c)}, after); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated company", "companies", after.ID, after.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if after.GSTIN != oldGSTIN {
		a.claimed(c.Request.Context(), after)
	}
	ok(c, 200, "Business details saved", after)
}

// updateLogo saves the business's logo (Settings → Business), an image uploaded to the company, or none: PUT
// /company/logo {logo}. It is apart from the business details, which save as they are typed.
func (a *App) updateLogo(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var in struct {
		Logo    string   `json:"logo"`
		LogoFit *LogoFit `json:"logoFit"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid logo", err)
		return
	}
	in.Logo = strings.TrimSpace(in.Logo)
	fit, msg := cleanLogoFit(in.LogoFit)
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	if in.Logo == "" {
		fit = nil
	}
	var after Company
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Company
		if e := a.readCompany(ctx, tenant(c), &before); e != nil {
			return e
		}
		if in.Logo != "" {
			if e := a.validImages(ctx, tenant(c), []string{in.Logo}); e != nil {
				return e
			}
		}
		after = before
		after.Logo, after.LogoFit = in.Logo, fit
		change := bson.M{"$set": bson.M{"logo_img": in.Logo, "logo_fit": fit}}
		if fit == nil {
			change = bson.M{"$set": bson.M{"logo_img": in.Logo}, "$unset": bson.M{"logo_fit": ""}}
		}
		if in.Logo == "" {
			change = bson.M{"$unset": bson.M{"logo_img": "", "logo_fit": ""}}
		}
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tenant(c)}, change); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated logo", "companies", after.ID, after.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, map[bool]string{true: "Logo saved", false: "Logo removed"}[in.Logo != ""], after)
}

// cleanLogoFit checks how the logo is framed (LogoFit) and gives it back rounded; nil, or one that changes nothing, is
// none. A value out of range is refused with what is wrong.
func cleanLogoFit(f *LogoFit) (*LogoFit, string) {
	if f == nil {
		return nil, ""
	}
	bad := func(v float64) bool { return math.IsNaN(v) || math.IsInf(v, 0) }
	if bad(f.Size) || bad(f.Zoom) || bad(f.X) || bad(f.Y) {
		return nil, "Invalid logo size"
	}
	if f.Size != 0 && (f.Size < 10 || f.Size > 30) {
		return nil, "The logo's height must be 10 to 30 mm"
	}
	if f.Zoom != 0 && (f.Zoom < 1 || f.Zoom > 4) {
		return nil, "The logo's zoom must be 1 to 4 times"
	}
	if f.X < 0 || f.X > 1 || f.Y < 0 || f.Y > 1 {
		return nil, "Invalid logo position"
	}
	if f.Shape != "" && f.Shape != "square" && f.Shape != "wide" {
		return nil, "The logo's shape must be its own, square or wide"
	}
	round := func(v float64, places float64) float64 { p := math.Pow(10, places); return math.Round(v*p) / p }
	out := &LogoFit{Size: round(f.Size, 1), Shape: f.Shape, Zoom: round(f.Zoom, 2), X: round(f.X, 3), Y: round(f.Y, 3)}
	if out.Size == 20 {
		out.Size = 0
	}
	if out.Zoom == 1 {
		out.Zoom = 0
	}
	if out.Size == 0 && out.Shape == "" && out.Zoom == 0 && out.X == 0.5 && out.Y == 0.5 {
		return nil, ""
	}
	return out, ""
}

var (
	pageSizes  = []string{"A4", "A5", "Letter", "Legal"}
	copyNames  = []string{"Original", "Duplicate", "Triplicate"}
	printParts = []string{"businessType", "companyAddress", "companyPhone", "companyEmail", "companyGstin", "companyPan", "partyBusiness", "partyAddress", "partyPhone", "partyEmail", "partyGstin", "hsn", "bags", "balance", "notes", "comments", "signature", "amountWords", "upiQr", "slipTouch", "slipRates", "slipReceiver"}
	// The colours a printout's title, rules and table heads can take.
	printAccents = []string{"black", "blue", "green", "maroon", "gold", "purple"}
	// The text sizes a printout can take besides normal (blank), smallest first.
	textSizes = []string{"xsmall", "small", "large", "xlarge", "xxlarge"}
)

// updatePrint saves the company's print settings, shared by everyone who prints its documents.
func (a *App) updatePrint(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var in PrintSettings
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid print settings", err)
		return
	}
	in.SignLabel = strings.TrimSpace(in.SignLabel)
	// Portrait is stored as blank; two copies on one sheet lie side by side, so the sheet is landscape.
	if in.Orientation == "portrait" {
		in.Orientation = ""
	}
	if in.PerPage == 2 {
		in.Orientation = "landscape"
	}
	valid := slices.Contains(pageSizes, in.PageSize) && (in.Orientation == "" || in.Orientation == "landscape") && (in.PerPage == 1 || in.PerPage == 2) && len(in.Copies) >= 1 && len(in.SignLabel) <= 60
	for _, list := range []struct{ got, allowed []string }{{in.Copies, copyNames}, {in.Show, printParts}} {
		for i, x := range list.got {
			valid = valid && slices.Contains(list.allowed, x) && !slices.Contains(list.got[:i], x)
		}
	}
	if !valid {
		fail(c, 400, "Choose a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters")
		return
	}
	if msg := cleanPrintLook(&in); msg != "" {
		fail(c, 400, msg)
		return
	}
	if s := in.Statement; s != nil {
		if s.Orientation == "portrait" {
			s.Orientation = ""
		}
		if s.Margin == "normal" {
			s.Margin = ""
		}
		if s.PerPage == 2 {
			s.Orientation = "landscape"
		}
		if (s.PageSize != "" && !slices.Contains(pageSizes, s.PageSize)) || (s.Orientation != "" && s.Orientation != "landscape") || (s.Margin != "" && s.Margin != "narrow" && s.Margin != "wide") || s.PerPage < 0 || s.PerPage > 2 ||
			(s.TextSize != "" && s.TextSize != "normal" && !slices.Contains(textSizes, s.TextSize)) {
			fail(c, 400, "Choose the statements' page size, portrait or landscape, margins, 1 or 2 copies a sheet and a text size")
			return
		}
	}
	pagesSent := in.Pages != nil
	pages, msg := cleanPages(in.Pages)
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	in.Pages = pages
	var after Company
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.checkPages(ctx, tenant(c), in.Pages); e != nil {
			return e
		}
		for _, id := range []string{in.SignImage, in.LogoImage} {
			if id != "" {
				if e := a.validImages(ctx, tenant(c), []string{id}); e != nil {
					return e
				}
			}
		}
		var before Company
		if e := a.readCompany(ctx, tenant(c), &before); e != nil {
			return e
		}
		after = before
		// AnnexOne Desktop's Print settings page does not send the statements' sheet: it stays as stored.
		if in.Statement == nil && before.Print != nil {
			in.Statement = before.Print.Statement
		}
		if !pagesSent && before.Print != nil {
			in.Pages = before.Print.Pages
		}
		// The logo is a business detail (Company.Logo) since v1.15; one sent with the print settings (an older AnnexOne
		// Desktop) becomes the business's logo, and the print settings keep none.
		set := bson.M{"print": in}
		if in.LogoImage != "" {
			after.Logo, set["logo_img"] = in.LogoImage, in.LogoImage
		}
		in.LogoImage, set["print"] = "", in
		after.Print = &in
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tenant(c)}, bson.M{"$set": set}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated print settings", "companies", after.ID, after.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Print settings saved", after)
}

var (
	ifscPattern    = regexp.MustCompile(`^[A-Z]{4}0[A-Z0-9]{6}$`)
	accountPattern = regexp.MustCompile(`^[0-9]{6,20}$`)
	upiPattern     = regexp.MustCompile(`^[a-zA-Z0-9._-]{2,64}@[a-zA-Z0-9.]{2,64}$`)
)

// cleanPrintLook tidies and checks how printouts look and the terms and footer they carry; the message says what to fix.
func cleanPrintLook(p *PrintSettings) string {
	p.Terms, p.Footer = strings.TrimSpace(p.Terms), strings.TrimSpace(p.Footer)
	if p.Accent == "black" {
		p.Accent = ""
	}
	if p.TextSize == "normal" {
		p.TextSize = ""
	}
	if p.Margin == "normal" {
		p.Margin = ""
	}
	switch {
	case p.Accent != "" && !slices.Contains(printAccents, p.Accent):
		return "Choose a print colour from the list"
	case p.TextSize != "" && !slices.Contains(textSizes, p.TextSize):
		return "Choose a text size from extra small to huge"
	case p.Margin != "" && p.Margin != "narrow" && p.Margin != "wide":
		return "Choose narrow, normal or wide margins"
	case len(p.Terms) > 1500 || strings.Count(p.Terms, "\n") > 15:
		return "Terms and conditions are up to 1500 characters on up to 16 lines"
	case len(p.Footer) > 150 || strings.ContainsAny(p.Footer, "\r\n"):
		return "The footer is one line of up to 150 characters"
	}
	return ""
}

// cleanPayTo tidies and checks the business's bank account and UPI ID (business details); the message says what to
// fix. A bank with nothing filled in is none.
func cleanPayTo(c *Company) string {
	c.UPI = strings.TrimSpace(c.UPI)
	if b := c.Bank; b != nil {
		b.Name, b.Holder, b.Branch = titleWords(b.Name), strings.Join(strings.Fields(b.Holder), " "), titleWords(b.Branch)
		b.Account, b.IFSC = strings.ReplaceAll(strings.TrimSpace(b.Account), " ", ""), strings.ToUpper(strings.TrimSpace(b.IFSC))
		if *b == (BankDetails{}) {
			c.Bank = nil
		}
	}
	if c.UPI != "" && !upiPattern.MatchString(c.UPI) {
		return "Enter a UPI ID like shop@okaxis, or leave it blank"
	}
	if b := c.Bank; b != nil {
		switch {
		case len(b.Name) > 80 || len(b.Holder) > 100 || len(b.Branch) > 80:
			return "The bank, account name and branch are up to 80, 100 and 80 characters"
		case b.Account != "" && !accountPattern.MatchString(b.Account):
			return "An account number is 6 to 20 digits"
		case b.IFSC != "" && !ifscPattern.MatchString(b.IFSC):
			return "An IFSC is 11 characters, like SBIN0001234"
		}
	}
	return ""
}

// moveBankToDetails moves the bank account and UPI ID that print settings held before they became business details,
// once at start-up (and after a restore of an older backup).
func (a *App) moveBankToDetails(ctx context.Context) {
	companies := a.db.Collection("companies")
	for _, key := range []string{"bank", "upi"} {
		res, err := companies.UpdateMany(ctx, bson.M{"print." + key: bson.M{"$exists": true}}, bson.A{bson.M{"$set": bson.M{key: "$print." + key}}, bson.M{"$unset": "print." + key}})
		if err != nil {
			log.Printf("companies: moving print.%s to the business details failed: %v", key, err)
		} else if res.ModifiedCount > 0 {
			log.Printf("companies: %d %s details moved from print settings to business details", res.ModifiedCount, key)
		}
	}
}

// moveLogos moves the logo from the print settings to the business details (Company.Logo), once (v1.15): the general
// print settings' logo, else the first print page that had its own. The pages' own logos are taken off.
func (a *App) moveLogos(ctx context.Context) {
	companies := a.db.Collection("companies")
	cur, err := companies.Find(ctx, bson.M{"logo_img": bson.M{"$exists": false}, "print": bson.M{"$exists": true}}, options.Find().SetProjection(bson.M{"print": 1}))
	if err != nil {
		log.Printf("companies: moving logos failed: %v", err)
		return
	}
	var rows []Company
	if err := cur.All(ctx, &rows); err != nil {
		log.Printf("companies: moving logos failed: %v", err)
		return
	}
	moved := 0
	for _, co := range rows {
		logo := co.Print.LogoImage
		for _, key := range slices.Sorted(maps.Keys(co.Print.Pages)) {
			if p := co.Print.Pages[key]; logo == "" && p != nil && p.Own && p.LogoImage != "" {
				logo = p.LogoImage
			}
		}
		unset := bson.M{"print.logo": ""}
		for key := range co.Print.Pages {
			unset["print.pages."+key+".logo"] = ""
		}
		change := bson.M{"$unset": unset}
		if logo != "" {
			change["$set"] = bson.M{"logo_img": logo}
			moved++
		}
		if _, err := companies.UpdateOne(ctx, bson.M{"_id": co.ID}, change); err != nil {
			log.Printf("companies: moving the logo of %s failed: %v", co.ID, err)
		}
	}
	if moved > 0 {
		log.Printf("companies: %d logos moved from print settings to business details", moved)
	}
}

// settingsOf is the company's settings, or the defaults before they are first saved:
// Gold with the Gold | Silver switch, weights to 3 decimals, low-stock emails to the business email.
// A saved metal that is no longer in the list falls back to the first one.
func settingsOf(c Company) Settings {
	s := Settings{Metal: "Gold", WeightDecimals: 3, LowStockMail: true, MailTo: []string{}}
	if c.Settings != nil {
		s = *c.Settings
	}
	s.Metals = metalsOf(s)
	if !knownMetal(s, s.Metal) {
		s.Metal = Metal(s.Metals[0].Name)
	}
	return s
}

// updateSettings saves how the company works, shared by everyone in it.
func (a *App) updateSettings(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var in Settings
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid settings", err)
		return
	}
	mailTo := []string{}
	for _, e := range cleanList(in.MailTo) {
		if e = strings.ToLower(e); !validEmail(e) {
			fail(c, 400, "Enter valid email addresses for low-stock emails")
			return
		}
		if !slices.Contains(mailTo, e) {
			mailTo = append(mailTo, e)
		}
	}
	in.MailTo = mailTo
	metals, err := cleanMetals(in.Metals)
	if err != nil {
		operationError(c, err)
		return
	}
	in.Metals = metals
	if err = cleanGST(in.GST); err != nil {
		operationError(c, err)
		return
	}
	if !knownMetal(in, in.Metal) || in.WeightDecimals < 0 || in.WeightDecimals > 3 || len(in.MailTo) > 5 {
		fail(c, 400, "Choose a metal from the list, 0 to 3 decimals for weights and up to 5 email addresses")
		return
	}
	if in.RackClear && (in.RackClearMg < 1 || in.RackClearMg > maxWeight || !validRackClear(in.RackClearAfter, in.RackClearUnit)) {
		fail(c, 400, "For rack auto-remove, enter a weight above zero and 1, 2, 6 or 12 months, or 1–3650 days")
		return
	}
	if in.RackLowMg < 0 || in.RackLowMg > maxWeight {
		fail(c, 400, "Enter a low rack weight of zero or more")
		return
	}
	if in.WorkDays < 0 || in.WorkDays > 31 || in.WorkMinutes < 0 || in.WorkMinutes > 24*60 || (in.WorkMinutes > 0 && in.WorkMinutes < 30) {
		fail(c, 400, "Working days are 1–31 a month and working hours ½–24 a day")
		return
	}
	if in.DueDays < 0 || in.DueDays > 3650 || (in.DueAlert && in.DueDays < 1) || in.DueMinPaise < 0 || in.DueMinPaise > maxMoney || in.DueMinFineMg < 0 || in.DueMinFineMg > maxWeight {
		fail(c, 400, "For customer dues, enter 1 to 3650 days and an amount and fine of zero or more")
		return
	}
	if in.AESAccept != "" && in.AESAccept != "sign" {
		fail(c, 400, "Accept received invoices with a click or with a signature")
		return
	}
	var after Company
	wasOff, reworked := false, 0
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Company
		if e := a.readCompany(ctx, tenant(c), &before); e != nil {
			return e
		}
		after, wasOff, reworked = before, settingsOf(before).AESReceiveOff, 0
		// A metal that is renamed or taken out of the list must not leave records, balances or stock behind
		// in it, and one in use keeps its type: precious stock is by touch, imitation stock by weight and pieces.
		for _, m := range metalsOf(settingsOf(before)) {
			kept := knownMetal(in, Metal(m.Name))
			if kept && isImitation(in, Metal(m.Name)) == (m.Type == "imitation") {
				continue
			}
			n, e := a.metalUses(ctx, tenant(c), Metal(m.Name))
			if e != nil {
				return e
			}
			if n > 0 || companyStock(before, Metal(m.Name)) != 0 {
				if kept {
					return businessError(m.Name + " holds products, documents, balances or metal stock, so it stays " + m.Type)
				}
				return businessError(m.Name + " holds products, racks, documents, balances or metal stock, deleted ones too, so it cannot be renamed or removed")
			}
		}
		// A metal shown to other decimals (or in another unit) keeps its open bills' and payments' fine to them, and
		// its balances follow (finedecimals.go), so what every page shows still adds up.
		for _, m := range in.Metals {
			name := Metal(m.Name)
			if !knownMetal(settingsOf(before), name) || fineStep(settingsOf(before), name) == fineStep(in, name) {
				continue
			}
			n, e := a.reworkFine(ctx, c, in, name)
			if e != nil {
				return e
			}
			reworked += n
		}
		after.Settings = &in
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tenant(c)}, bson.M{"$set": bson.M{"set": in}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated settings", "companies", after.ID, after.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if wasOff && !in.AESReceiveOff {
		a.claimed(c.Request.Context(), after)
	}
	// New rules apply at once; if this check fails, the hourly one catches up.
	removed, err := a.clearRacks(c.Request.Context(), after)
	if err != nil {
		log.Printf("rack auto-remove for %s: %v", after.ID, err)
	}
	message := "Settings saved"
	if removed > 0 {
		message = fmt.Sprintf("Settings saved. %d unused rack line%s removed", removed, map[bool]string{false: "s"}[removed == 1])
	}
	if reworked > 0 {
		message += fmt.Sprintf(". Fine of open bills, payments and balances is now to the new decimals (%d changed)", reworked)
		a.changed(after.ID, "records", "")
	}
	ok(c, 200, message, after)
}
func (a *App) me(c *gin.Context) {
	var company Company
	if err := a.readCompany(c.Request.Context(), tenant(c), &company); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": "Signed in", "user": actor(c), "company": company, "csrfToken": c.MustGet("session").(Session).CSRF, "root": a.isRoot(actor(c)), "firms": a.firmList(c.Request.Context(), actor(c), c.MustGet("session").(Session)), "access": c.MustGet("access")})
}
func (a *App) logout(c *gin.Context) {
	token, _ := sessionToken(c)
	u := actor(c)
	if len(token) == 64 {
		// The session goes with what hangs on it: its place in the person's list and the root console's unlock.
		key := sessionKey(token)
		if err := a.redis.Del(c.Request.Context(), key, a.rootUnlockFor(key)).Err(); err != nil {
			fail(c, 503, "Could not end session; please retry")
			return
		}
		a.hotSessions.forget(key)
		_ = a.redis.SRem(c.Request.Context(), userSessionsKey(u.ID), key).Err()
	}
	if err := a.auditChange(c.Request.Context(), c, "signed out", "users", u.ID, u.Name+" signed out", map[string]any{"signedIn": true}, map[string]any{"signedIn": false}); err != nil {
		dbError(c, err)
		return
	}
	c.SetSameSite(http.SameSiteStrictMode)
	c.SetCookie("annexprime_session", "", -1, "/api", "", a.cfg.SecureCookies, true)
	ok(c, 200, "Signed out", nil)
}
func canWrite(role, kind string) bool {
	if role == "owner" || role == "admin" {
		return true
	}
	if role == "manager" {
		return kind != "team"
	}
	if role == "accountant" {
		return kind == "invoices" || kind == "retail" || kind == "estimates" || kind == "payments" || kind == "expenses" || kind == "customers" || kind == "employees" || kind == "works" || kind == "wages"
	}
	if role == "staff" {
		return kind == "customers" || kind == "orders" || kind == "estimates"
	}
	return false
}

func requireWrite(c *gin.Context, kind string) bool {
	if !canWrite(actor(c).Role, kind) {
		fail(c, 403, "Your role does not allow this action")
		return false
	}
	return true
}

// staffHidden is what staff cannot read at all: what the company spends and pays its people. Every other
// module stays readable, because orders and estimates need products, customers and past documents.
var staffHidden = []string{"expenses", "employees", "works", "wages"}

func canRead(role, kind string) bool {
	return (role != "staff" && role != "viewer") || !slices.Contains(staffHidden, kind)
}

func requireRead(c *gin.Context, kind string) bool {
	if !canRead(actor(c).Role, kind) {
		fail(c, 403, "Your role does not allow this")
		return false
	}
	return true
}
