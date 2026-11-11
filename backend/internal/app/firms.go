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
// Every company opens with a password of its own: the registered company with the account's, each other firm with
// the one it was registered with (a firm from before then opens with the account's until it is given one), and on a
// device with the M-Pin saved there for it (mpin.go). Signing in with a password opens every company that password
// opens (Session.Open) and starts in the one the account worked in last when it is among them (User.LastFirm), else
// in the first; so signing out of a firm and in again comes back to it. Switching to a company the sign-in has not
// opened asks for its password or its M-Pin on this device; once given, it stays open for the sign-in. The account
// itself (registering companies, their passwords, backups) is for a sign-in that opened the registered company.
const maxFirms = 5

// Firm is one of an account's firms as the account menu lists it.
type Firm struct {
	ID    string `json:"id"`
	Name  string `json:"name"`
	GSTIN string `json:"gstin"`
	City  string `json:"city"`
	Main  bool   `json:"main"`        // the company the account registered
	Own   bool   `json:"ownPassword"` // a firm with a password of its own; the registered company's is the account's
	Open  bool   `json:"open"`        // this sign-in switches to it without a password
	Pin   int    `json:"pin"`         // digits of this device's M-Pin for it; 0: none
}

// firmIDs is every company the account runs, the registered one first.
func firmIDs(u User) []string { return append([]string{u.TenantID}, u.Firms...) }

// firmCompanies reads the account's companies in order, the registered one first, with what the menu shows and each
// one's own password. A team member's account has its one company.
func (a *App) firmCompanies(ctx context.Context, u User) ([]Company, error) {
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": firmIDs(u)}}, options.Find().SetProjection(bson.M{"name": 1, "gstin": 1, "city": 1, "pwd_h": 1}))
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

// ownLock: the company opens with a password of its own, not the account's.
func ownLock(u User, company Company) bool {
	return company.ID != u.TenantID && company.PasswordHash != ""
}

// companyPassword checks a password against the one that opens the company.
func companyPassword(u User, company Company, password string) bool {
	hash := u.PasswordHash
	if ownLock(u, company) {
		hash = company.PasswordHash
	}
	return password != "" && len(password) <= 72 && bcrypt.CompareHashAndPassword([]byte(hash), []byte(password)) == nil
}

// accountOpens: the companies the account's own password opens: the registered one and every firm without its own.
func accountOpens(u User, companies []Company) []string {
	out := []string{}
	for _, f := range companies {
		if !ownLock(u, f) {
			out = append(out, f.ID)
		}
	}
	return out
}

// passwordOpens: the companies a password opens, in order; none when it is wrong for all of them.
func passwordOpens(u User, companies []Company, password string) []string {
	account := bcrypt.CompareHashAndPassword([]byte(u.PasswordHash), []byte(password)) == nil
	out := []string{}
	for _, f := range companies {
		if !ownLock(u, f) {
			if account {
				out = append(out, f.ID)
			}
		} else if bcrypt.CompareHashAndPassword([]byte(f.PasswordHash), []byte(password)) == nil {
			out = append(out, f.ID)
		}
	}
	return out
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

// firmList is the account's firms for the menu: an owner's, in order, with which this sign-in has open and which
// have an M-Pin on its device; a team member works in one company and has none.
func (a *App) firmList(ctx context.Context, u User, s Session) []Firm {
	out := []Firm{}
	if u.Role != "owner" {
		return out
	}
	rows, err := a.firmCompanies(ctx, u)
	if err != nil {
		return out
	}
	open, pins := sessionOpens(s, u, rows), a.devicePins(ctx, u.ID, s.Device)
	for _, f := range rows {
		out = append(out, Firm{ID: f.ID, Name: f.Name, GSTIN: f.GSTIN, City: f.City, Main: f.ID == u.TenantID, Own: ownLock(u, f), Open: slices.Contains(open, f.ID), Pin: pins[f.ID]})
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
// own business details and its own password. It starts with the default settings and no records; the owner switches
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
		Password string `json:"password"`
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
	if !validPassword(in.Password) {
		fail(c, 400, "Give the company a password of its own: 8–72 characters")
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
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), 12)
	if err != nil {
		fail(c, 500, "Unable to secure password")
		return
	}
	firm.ID, firm.Slug, firm.Currency, firm.CreatedAt, firm.Owner, firm.PasswordHash = uuid.NewString(), slug, "INR", time.Now().UTC(), u.ID, string(hash)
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
	// The one who registered it knows its password, so this sign-in has it open.
	if s := c.MustGet("session").(Session); s.Open != nil {
		s.Open = append(slices.Clone(s.Open), firm.ID)
		_ = a.saveSession(ctx, c, s)
	}
	// Invoices other businesses made toward its GSTIN wait for it, as for a newly registered company.
	a.claimed(ctx, firm)
	ok(c, 201, firm.Name+" registered with its own password. Switch to it from the sidebar to set it up.", firm)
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

// switchFirm: POST /firms/:id/switch {password | mpin}, the session works in another of the account's firms from
// now on. A firm this sign-in has not opened takes its password, or this device's M-Pin for it; a wrong password
// counts toward a lock-out as at sign-in. The account remembers it as the company to start in next time.
func (a *App) switchFirm(c *gin.Context) {
	u := actor(c)
	id := c.Param("id")
	if u.Role != "owner" || !slices.Contains(firmIDs(u), id) {
		fail(c, 404, "This company is not on your account")
		return
	}
	var in struct {
		Password string `json:"password"`
		Pin      string `json:"mpin"`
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
		fails := failKey(c.ClientIP(), "firm:"+u.ID)
		switch {
		case in.Pin != "":
			if !pinPattern.MatchString(in.Pin) {
				fail(c, 400, "Enter the M-Pin: 4 to 6 digits")
				return
			}
			if s.Device == "" {
				fail(c, 404, "No M-Pin is saved on this device for "+rows[i].Name+". Use its password.")
				return
			}
			p, found := a.takePinTry(c, pinKey(s.Device, id))
			if !found || !a.pinMatches(c, p, u, in.Pin, 422) {
				return
			}
			open = append(open, pinOpens(u, rows, rows[i])...)
		case in.Password != "":
			if a.lockedOut(ctx, fails) {
				fail(c, 429, "Too many wrong passwords. Try again in 15 minutes.")
				return
			}
			got := []string{}
			if len(in.Password) <= 72 {
				got = passwordOpens(u, rows, in.Password)
			}
			if !slices.Contains(got, id) {
				a.countFail(ctx, fails)
				fail(c, 422, "That is not the password of "+rows[i].Name)
				return
			}
			_ = a.redis.Del(ctx, fails).Err()
			open = append(open, got...)
		default:
			fail(c, 423, rows[i].Name+" has a password of its own. Enter it, or its M-Pin on this device, to switch to it.")
			return
		}
		slices.Sort(open)
		open = slices.Compact(open)
	}
	var company Company
	if err = a.db.Collection("companies").FindOne(ctx, bson.M{"_id": id}).Decode(&company); err != nil {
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

// setFirmPassword: PATCH /firms/:id {password, current}, a firm's own password, set or changed with the account's
// password. The firm's M-Pins on other devices go, and other sign-ins lose it: those working in it are signed out.
// The registered company's password is the account's, changed under Account.
func (a *App) setFirmPassword(c *gin.Context) {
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
		Password string `json:"password"`
		Current  string `json:"current"`
	}
	if c.ShouldBindJSON(&in) != nil || len(in.Current) > 72 || !validPassword(in.Password) {
		fail(c, 400, "Enter your account's password and the company's new 8–72 character password")
		return
	}
	if !fullAccess(c) {
		fail(c, 403, "Sign in with your account's password to set a company's password")
		return
	}
	if bcrypt.CompareHashAndPassword([]byte(u.PasswordHash), []byte(in.Current)) != nil {
		fail(c, 422, "Your account's password is not right")
		return
	}
	ctx, s := c.Request.Context(), c.MustGet("session").(Session)
	var company Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": id}).Decode(&company); err != nil {
		dbError(c, err)
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), 12)
	if err != nil {
		fail(c, 500, "Unable to secure password")
		return
	}
	had := company.PasswordHash != ""
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": id, "own": u.ID}, bson.M{"$set": bson.M{"pwd_h": string(hash)}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "changed firm password", "companies", id, u.Name+" set the password of "+company.Name, map[string]any{"ownPassword": had}, map[string]any{"ownPassword": true})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	if _, err = a.db.Collection("mpins").DeleteMany(ctx, bson.M{"uid": u.ID, "tid": id, "dev": bson.M{"$ne": s.Device}}); err != nil {
		log.Printf("firm password: could not remove the M-Pins of %s: %v", id, err)
	}
	if err = a.closeFirm(ctx, u.ID, id, c.GetString("sessionKey")); err != nil {
		log.Printf("firm password: could not close %s on the other sign-ins: %v", id, err)
	}
	// This sign-in knows the new password, so the firm stays open here.
	if s.Open != nil && !slices.Contains(s.Open, id) {
		s.Open = append(slices.Clone(s.Open), id)
		_ = a.saveSession(ctx, c, s)
	}
	a.changed(u.TenantID, "devices", "")
	ok(c, 200, company.Name+" now opens with its new password. Your other devices need it to switch to it.", nil)
}

// closeFirm takes a firm off every other sign-in of the account: those working in it are signed out, the rest must
// give its password again to switch to it.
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
