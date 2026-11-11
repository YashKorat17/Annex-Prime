package app

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"regexp"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

// Firms: one owner's account runs up to maxFirms businesses, each a company of its own with its own GSTIN,
// business details, logo, settings, team and books (Shreeji Silver, Annex Enterprise). The first is the company
// the owner registered (User.TenantID); the others are listed on the owner (User.Firms) and name their owner
// (Company.Owner). The account's sign-in, devices and username stay one. A session works in one firm at a time
// (Session.TenantID); switching changes only that, so every tab of the browser follows, and a tab still showing the
// firm it left is turned back by the X-Firm check in authenticate.
//
// The account has one password, and it opens the registered company. The other firms have no password: each is
// locked with an M-Pin of its own (Company.PinHash), set by the owner under Settings → Companies with the account's
// password, the same on every device; a firm without one opens with the account's password. Signing in opens the
// registered company and every firm without an M-Pin (Session.Open), and starts in the company the account worked in
// last (User.LastFirm) once it is open, else in the first; a locked one worked in last is asked for at once (resume).
// Switching to a locked firm the sign-in has not opened asks for its M-Pin; once given, it stays open for the sign-in.
// Five wrong M-Pins in a row lock the firm for that account for 15 minutes. A device can also keep a sign-in M-Pin for
// a company (mpin.go). The account itself (registering companies, their M-Pins, backups) is for a sign-in that opened
// the registered company.
const maxFirms = 5

// Firm is one of an account's firms as the account menu lists it.
type Firm struct {
	ID     string `json:"id"`
	Name   string `json:"name"`
	GSTIN  string `json:"gstin"`
	City   string `json:"city"`
	Main   bool   `json:"main"`   // the company the account registered
	Locked bool   `json:"locked"` // a firm with an M-Pin of its own; the others open with the account's password
	Open   bool   `json:"open"`   // this sign-in switches to it without its M-Pin
	Pin    int    `json:"pin"`    // digits of its M-Pin; 0: none
}

// firmPinTries is how many wrong M-Pins in a row lock a firm for an account, for failWindow.
const firmPinTries = 5

func firmPinKey(userID, firm string) string { return "annexprime:firm-pin-fails:" + userID + ":" + firm }

// dropFirmPasswords takes the passwords firms had before they were locked with M-Pins, once at start-up: such a firm
// opens with the account's password until the owner gives it an M-Pin.
func (a *App) dropFirmPasswords(ctx context.Context) {
	res, err := a.db.Collection("companies").UpdateMany(ctx, bson.M{"pwd_h": bson.M{"$exists": true}}, bson.M{"$unset": bson.M{"pwd_h": ""}})
	if err != nil {
		log.Printf("firms: removing the old firm passwords failed: %v", err)
	} else if res.ModifiedCount > 0 {
		log.Printf("firms: %d firm passwords removed; those firms open with the account's password until they get an M-Pin", res.ModifiedCount)
	}
}

// firmIDs is every company the account runs, the registered one first.
func firmIDs(u User) []string { return append([]string{u.TenantID}, u.Firms...) }

// firmCompanies reads the account's companies in order, the registered one first, with what the menu shows and each
// one's M-Pin. A team member's account has its one company.
func (a *App) firmCompanies(ctx context.Context, u User) ([]Company, error) {
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": firmIDs(u)}}, options.Find().SetProjection(bson.M{"name": 1, "gstin": 1, "city": 1, "pin_h": 1, "pin_n": 1}))
	if err != nil {
		return nil, err
	}
	var rows []Company
	if err = cur.All(ctx, &rows); err != nil {
		return nil, err
	}
	out := make([]Company, 0, len(rows))
	for _, id := range firmIDs(u) {
		if i := slices.IndexFunc(rows, func(c Company) bool { return c.ID == id }); i >= 0 {
			out = append(out, rows[i])
		}
	}
	return out, nil
}

// pinLock: a firm locked with an M-Pin of its own; the registered company never is.
func pinLock(u User, company Company) bool {
	return company.ID != u.TenantID && company.PinHash != ""
}

// accountPassword checks the account's password, the one password an account has.
func accountPassword(u User, password string) bool {
	return password != "" && len(password) <= 72 && bcrypt.CompareHashAndPassword([]byte(u.PasswordHash), []byte(password)) == nil
}

// accountOpens: the companies the account's password opens: the registered one and every firm without an M-Pin.
func accountOpens(u User, companies []Company) []string {
	out := []string{}
	for _, f := range companies {
		if !pinLock(u, f) {
			out = append(out, f.ID)
		}
	}
	return out
}

// passwordOpens: the companies a password opens, in order; none when it is not the account's.
func passwordOpens(u User, companies []Company, password string) []string {
	if !accountPassword(u, password) {
		return []string{}
	}
	return accountOpens(u, companies)
}

// sessionOpens: the companies a sign-in works in without a password. A session from before kept none: it signed in
// with the account's password, so it opens what that opens, and the company it is in.
func sessionOpens(s Session, u User, companies []Company) []string {
	if s.Open != nil {
		return s.Open
	}
	out := accountOpens(u, companies)
	if !slices.Contains(out, s.TenantID) {
		out = append(out, s.TenantID)
	}
	return out
}

// fullAccess: the sign-in opened the account's registered company, with the account's password or its M-Pin, so it
// may act for the whole account.
func fullAccess(c *gin.Context) bool {
	s, _ := c.MustGet("session").(Session)
	return s.Open == nil || slices.Contains(s.Open, actor(c).TenantID)
}

// startIn: the company a sign-in starts in: the one the account worked in last when it opens, else the first.
func startIn(u User, open []string) string {
	if u.LastFirm != "" && slices.Contains(open, u.LastFirm) {
		return u.LastFirm
	}
	return open[0]
}

// firmList is the account's firms for the menu: an owner's, in order, with which this sign-in has open and which are
// locked with an M-Pin; a team member works in one company and has none.
func (a *App) firmList(ctx context.Context, u User, s Session) []Firm {
	out := []Firm{}
	if u.Role != "owner" {
		return out
	}
	rows, err := a.firmCompanies(ctx, u)
	if err != nil {
		return out
	}
	open := sessionOpens(s, u, rows)
	for _, f := range rows {
		locked := pinLock(u, f)
		out = append(out, Firm{ID: f.ID, Name: f.Name, GSTIN: f.GSTIN, City: f.City, Main: f.ID == u.TenantID, Locked: locked, Open: slices.Contains(open, f.ID), Pin: map[bool]int{true: f.PinLength}[locked]})
	}
	return out
}

// emailFree says a business email may go on one of this owner's firms: their own sign-in email, or one no other
// account holds (as a sign-in or on a business). A firm may share it with the owner's other firms.
func (a *App) emailFree(ctx context.Context, email string, owner User) error {
	if email == owner.Email {
		return nil
	}
	if n, err := a.db.Collection("users").CountDocuments(ctx, bson.M{"email": email, "_id": bson.M{"$ne": owner.ID}}); err != nil {
		return err
	} else if n > 0 {
		return businessError(takenWords["email"])
	}
	if n, err := a.db.Collection("companies").CountDocuments(ctx, bson.M{"email": email, "_id": bson.M{"$nin": firmIDs(owner)}}); err != nil {
		return err
	} else if n > 0 {
		return businessError(takenWords["email"])
	}
	return nil
}

var slugJunk = regexp.MustCompile(`[^a-z0-9]+`)

// freeSlug makes a firm's company ID from its name, numbered when the name is taken: shreeji-silver, shreeji-silver-2.
func (a *App) freeSlug(ctx context.Context, name string) (string, error) {
	base := strings.Trim(slugJunk.ReplaceAllString(strings.ToLower(name), "-"), "-")
	if len(base) > 40 {
		base = strings.Trim(base[:40], "-")
	}
	if len(base) < 3 {
		base = "firm"
	}
	for i := 1; i <= 50; i++ {
		slug := base
		if i > 1 {
			slug = fmt.Sprintf("%s-%d", base, i)
		}
		n, err := a.db.Collection("companies").CountDocuments(ctx, bson.M{"slug": slug})
		if err != nil {
			return "", err
		}
		if n == 0 {
			return slug, nil
		}
	}
	return base + "-" + strings.ToLower(uuid.NewString()[:6]), nil
}

// listFirms: GET /firms, the account's firms.
func (a *App) listFirms(c *gin.Context) {
	firms := a.firmList(c.Request.Context(), actor(c), c.MustGet("session").(Session))
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d firms", len(firms)), "data": firms})
}

// createFirm: POST /firms, another company registered on the owner's account from Settings → Companies, with its
// own business details and its own M-Pin. It starts with the default settings and no records; the owner switches
// to it from the sidebar, and this sign-in has it open.
func (a *App) createFirm(c *gin.Context) {
	u := actor(c)
	if u.Role != "owner" {
		fail(c, 403, "Only the owner of the account can register another company")
		return
	}
	if !fullAccess(c) {
		fail(c, 403, "Sign in with your account's password to register another company")
		return
	}
	var in struct {
		Company
		Pin string `json:"mpin"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid company details", err)
		return
	}
	firm, msg := cleanCompany(Company{Name: in.Name, BusinessType: in.BusinessType, Email: in.Email, Phone: in.Phone, Address: in.Address, City: in.City, State: in.State, Pincode: in.Pincode, GSTIN: in.GSTIN, PAN: in.PAN})
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	if words := pinProblem(in.Pin); words != "" {
		fail(c, 400, "Give the company an M-Pin of its own. "+words)
		return
	}
	if len(firmIDs(u)) >= maxFirms {
		fail(c, 409, fmt.Sprintf("An account can run up to %d companies", maxFirms))
		return
	}
	ctx := c.Request.Context()
	if words, err := a.taken(ctx, "", "", firm.GSTIN); err != nil {
		dbError(c, err)
		return
	} else if words != "" {
		fail(c, 409, words)
		return
	}
	if err := a.emailFree(ctx, firm.Email, u); err != nil {
		operationError(c, err)
		return
	}
	slug, err := a.freeSlug(ctx, firm.Name)
	if err != nil {
		dbError(c, err)
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Pin), 12)
	if err != nil {
		fail(c, 500, "Unable to secure the M-Pin")
		return
	}
	firm.ID, firm.Slug, firm.Currency, firm.CreatedAt, firm.Owner, firm.PinHash, firm.PinLength = uuid.NewString(), slug, "INR", time.Now().UTC(), u.ID, string(hash), len(in.Pin)
	err = a.tx(ctx, func(ctx context.Context) error {
		// The count is checked again here, so two firms added at once cannot pass the limit.
		res, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, fmt.Sprintf("firms.%d", maxFirms-2): bson.M{"$exists": false}}, bson.M{"$push": bson.M{"firms": firm.ID}})
		if e != nil {
			return e
		}
		if res.ModifiedCount != 1 {
			return businessError(fmt.Sprintf("An account can run up to %d companies", maxFirms))
		}
		if _, e = a.db.Collection("companies").InsertOne(ctx, firm); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "created firm", "companies", firm.ID, firm.Name+" added to "+u.Name+"'s account", nil, firm)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	// The one who registered it knows its M-Pin, so this sign-in has it open.
	if s := c.MustGet("session").(Session); s.Open != nil {
		s.Open = append(slices.Clone(s.Open), firm.ID)
		_ = a.saveSession(ctx, c, s)
	}
	// Invoices other businesses made toward its GSTIN wait for it, as for a newly registered company.
	a.claimed(ctx, firm)
	ok(c, 201, firm.Name+" registered with its own M-Pin. Switch to it from the sidebar to set it up.", firm)
}

// saveSession writes a changed session back over the one this request runs in, keeping its time left.
func (a *App) saveSession(ctx context.Context, c *gin.Context, s Session) error {
	data, err := json.Marshal(s)
	if err == nil {
		err = a.redis.SetArgs(ctx, c.GetString("sessionKey"), data, redis.SetArgs{KeepTTL: true, Mode: "XX"}).Err()
	}
	if err == nil {
		c.Set("session", s)
	}
	return err
}

// switchFirm: POST /firms/:id/switch {mpin}, the session works in another of the account's firms from now on. A
// locked firm this sign-in has not opened takes its M-Pin; five wrong ones in a row lock it for the account for 15
// minutes (422 on a wrong one, never 401: it must not sign out). The account remembers it as the company to start in.
func (a *App) switchFirm(c *gin.Context) {
	u := actor(c)
	id := c.Param("id")
	if u.Role != "owner" || !slices.Contains(firmIDs(u), id) {
		fail(c, 404, "This company is not on your account")
		return
	}
	var in struct {
		Pin      string `json:"mpin"`
		Password string `json:"password"` // the account's, only for a sign-in that opened nothing but a locked firm
	}
	_ = c.ShouldBindJSON(&in) // a company already open needs neither
	ctx := c.Request.Context()
	rows, err := a.firmCompanies(ctx, u)
	if err != nil {
		dbError(c, err)
		return
	}
	i := slices.IndexFunc(rows, func(f Company) bool { return f.ID == id })
	if i < 0 {
		fail(c, 404, "This company is not on your account")
		return
	}
	s := c.MustGet("session").(Session)
	open := slices.Clone(sessionOpens(s, u, rows))
	if !slices.Contains(open, id) {
		switch {
		case pinLock(u, rows[i]):
			if !a.firmPinOpens(c, u, rows[i], in.Pin) {
				return
			}
			open = append(open, id)
		case slices.Contains(open, u.TenantID):
			// The account's password opened this sign-in, and it opens every firm without an M-Pin.
			open = append(open, accountOpens(u, rows)...)
		case in.Password != "":
			// A sign-in that opened only a locked firm (with a device's M-Pin for it) gives the account's password once.
			fails := failKey(c.ClientIP(), "firm:"+u.ID)
			if a.lockedOut(ctx, fails) {
				fail(c, 429, "Too many wrong passwords. Try again in 15 minutes.")
				return
			}
			if !accountPassword(u, in.Password) {
				a.countFail(ctx, fails)
				fail(c, 422, "That is not your account's password")
				return
			}
			_ = a.redis.Del(ctx, fails).Err()
			open = append(open, accountOpens(u, rows)...)
		default:
			fail(c, 423, rows[i].Name+" opens with your account's password. Enter it to switch to it.")
			return
		}
		slices.Sort(open)
		open = slices.Compact(open)
	}
	var company Company
	if err = a.readCompany(ctx, id, &company); err != nil {
		dbError(c, err)
		return
	}
	s.TenantID, s.Open = id, open
	if err = a.saveSession(ctx, c, s); err != nil {
		fail(c, 503, "Could not switch company; try again")
		return
	}
	// The next sign-in starts here.
	if _, err = a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, bson.M{"$set": bson.M{"last_tid": id}}); err != nil {
		log.Printf("switch: could not remember the company of %s: %v", u.ID, err)
	}
	if err = a.auditChange(ctx, c, "switched firm", "companies", id, u.Name+" started working in "+company.Name, nil, map[string]any{"companyId": id}); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": "Working in " + company.Name, "user": u, "company": company, "csrfToken": s.CSRF, "root": a.isRoot(u), "firms": a.firmList(ctx, u, s)})
}

// firmPinOpens checks a locked firm's M-Pin for a switch, and writes the answer when it does not open it: 400 for no
// M-Pin or one of the wrong form, 429 while five wrong ones in a row rest it, and 422 with the tries left when wrong.
// The try is counted before the check, so tries sent side by side cannot get past the limit.
func (a *App) firmPinOpens(c *gin.Context, u User, firm Company, pin string) bool {
	if pin == "" {
		fail(c, 423, firm.Name+" is locked with an M-Pin. Enter it to switch to it.")
		return false
	}
	if !pinPattern.MatchString(pin) {
		fail(c, 400, "Enter the M-Pin of "+firm.Name+": 4 to 6 digits")
		return false
	}
	ctx, key := c.Request.Context(), firmPinKey(u.ID, firm.ID)
	n, err := a.bump(ctx, key, failWindow)
	if err != nil {
		fail(c, 503, "Could not check the M-Pin; try again")
		return false
	}
	if n > firmPinTries {
		ttl, _ := a.redis.TTL(ctx, key).Result()
		fail(c, 429, fmt.Sprintf("Wrong M-Pin %d times, so %s is locked for %d minutes. Its M-Pin can be changed under Settings → Companies.", firmPinTries, firm.Name, max(1, int(ttl.Round(time.Minute).Minutes()))))
		return false
	}
	if bcrypt.CompareHashAndPassword([]byte(firm.PinHash), []byte(pin)) != nil {
		if left := firmPinTries - int(n); left > 0 {
			fail(c, 422, fmt.Sprintf("Wrong M-Pin. %d %s left before %s locks for 15 minutes.", left, map[bool]string{true: "try", false: "tries"}[left == 1], firm.Name))
		} else {
			// The rest is a full 15 minutes from the last wrong try, not from the first.
			_ = a.redis.Expire(ctx, key, failWindow).Err()
			_ = a.auditChange(ctx, c, "locked firm", "companies", firm.ID, firm.Name+" locked for 15 minutes after "+fmt.Sprint(firmPinTries)+" wrong M-Pins", nil, map[string]any{"companyId": firm.ID})
			fail(c, 429, fmt.Sprintf("Wrong M-Pin %d times, so %s is locked for 15 minutes.", firmPinTries, firm.Name))
		}
		return false
	}
	_ = a.redis.Del(ctx, key).Err()
	return true
}

// setFirmPin: PATCH /firms/:id {mpin, current}, a firm's own M-Pin, set or changed with the account's password;
// {remove: true, current} takes it off, so the firm opens with the account's password again. Other sign-ins lose the
// firm (those working in it are signed out), and the sign-in M-Pins other devices keep for it go. The registered
// company opens with the account's password, changed under Account.
func (a *App) setFirmPin(c *gin.Context) {
	u, id := actor(c), c.Param("id")
	if id == u.TenantID {
		fail(c, 400, "The company you registered opens with your account's password; change that under Account")
		return
	}
	if u.Role != "owner" || !slices.Contains(u.Firms, id) {
		fail(c, 404, "This company is not on your account")
		return
	}
	var in struct {
		Pin     string `json:"mpin"`
		Remove  bool   `json:"remove"`
		Current string `json:"current"`
	}
	if c.ShouldBindJSON(&in) != nil || in.Current == "" || len(in.Current) > 72 {
		fail(c, 400, "Enter your account's password")
		return
	}
	if words := pinProblem(in.Pin); !in.Remove && words != "" {
		fail(c, 400, words)
		return
	}
	if !fullAccess(c) {
		fail(c, 403, "Sign in with your account's password to set a company's M-Pin")
		return
	}
	ctx, s := c.Request.Context(), c.MustGet("session").(Session)
	fails := failKey(c.ClientIP(), "firm:"+u.ID)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong passwords. Try again in 15 minutes.")
		return
	}
	if !accountPassword(u, in.Current) {
		a.countFail(ctx, fails)
		fail(c, 422, "Your account's password is not right")
		return
	}
	_ = a.redis.Del(ctx, fails).Err()
	var company Company
	if err := a.readCompany(ctx, id, &company); err != nil {
		dbError(c, err)
		return
	}
	update := bson.M{"$unset": bson.M{"pin_h": "", "pin_n": ""}}
	if !in.Remove {
		hash, err := bcrypt.GenerateFromPassword([]byte(in.Pin), 12)
		if err != nil {
			fail(c, 500, "Unable to secure the M-Pin")
			return
		}
		update = bson.M{"$set": bson.M{"pin_h": string(hash), "pin_n": len(in.Pin)}}
	}
	had := company.PinHash != ""
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": id, "own": u.ID}, update); e != nil {
			return e
		}
		words := u.Name + " set the M-Pin of " + company.Name
		if in.Remove {
			words = u.Name + " removed the M-Pin of " + company.Name
		}
		return a.auditChange(ctx, c, "changed firm M-Pin", "companies", id, words, map[string]any{"locked": had}, map[string]any{"locked": !in.Remove})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	_ = a.redis.Del(ctx, firmPinKey(u.ID, id)).Err()
	if !in.Remove {
		if _, err = a.db.Collection("mpins").DeleteMany(ctx, bson.M{"uid": u.ID, "tid": id, "dev": bson.M{"$ne": s.Device}}); err != nil {
			log.Printf("firm M-Pin: could not remove the device M-Pins of %s: %v", id, err)
		}
		if err = a.closeFirm(ctx, u.ID, id, c.GetString("sessionKey")); err != nil {
			log.Printf("firm M-Pin: could not close %s on the other sign-ins: %v", id, err)
		}
	}
	// This sign-in knows the M-Pin, so the firm stays open here.
	if s.Open != nil && !slices.Contains(s.Open, id) {
		s.Open = append(slices.Clone(s.Open), id)
		_ = a.saveSession(ctx, c, s)
	}
	a.changed(u.TenantID, "devices", "")
	if in.Remove {
		ok(c, 200, company.Name+" has no M-Pin now: it opens with your account's password.", nil)
		return
	}
	ok(c, 200, company.Name+" is locked with its new M-Pin. Your other devices need it to switch to it.", nil)
}

// closeFirm takes a firm off every other sign-in of the account: those working in it are signed out, the rest must
// give its M-Pin again to switch to it.
func (a *App) closeFirm(ctx context.Context, userID, firm, keep string) error {
	sessions, err := a.sessionsOf(ctx, userID)
	if err != nil {
		return err
	}
	for key, s := range sessions {
		if key == keep {
			continue
		}
		if s.TenantID == firm {
			_ = a.redis.Del(ctx, key).Err()
			_ = a.redis.SRem(ctx, userSessionsKey(userID), key).Err()
			continue
		}
		switch {
		case s.Open == nil:
			// A session from before opened what the account's password opened; this firm no longer is among them,
			// and the others are not known here, so it keeps the company it is in.
			s.Open = []string{s.TenantID}
		case slices.Contains(s.Open, firm):
			s.Open = slices.DeleteFunc(slices.Clone(s.Open), func(id string) bool { return id == firm })
		default:
			continue
		}
		if data, e := json.Marshal(s); e == nil {
			_ = a.redis.SetArgs(ctx, key, data, redis.SetArgs{KeepTTL: true, Mode: "XX"}).Err()
		}
	}
	return nil
}
