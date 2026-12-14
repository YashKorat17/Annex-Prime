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
	"annexprime/backend/internal/docdb/options"
	"golang.org/x/crypto/bcrypt"
)

// Firms: one owner's account runs up to maxFirms businesses, each a company of its own with its own GSTIN,
// business details, logo, settings, team and books (Shreeji Silver, Annex Enterprise). The first is the company
// the owner registered (User.TenantID); the others are listed on the owner (User.Firms) and name their owner
// (Company.Owner). The account's sign-in, devices and username stay one. A session works in one firm at a time
// (Session.TenantID); switching changes only that, so every tab of the browser follows, and a tab still showing the
// firm it left is turned back by the X-Firm check in authenticate.
//
// Only the registered company has a password: the account's. A company opens on a device with the M-Pin that device
// keeps for it (mpin.go), added under Settings → Devices with the account's password while working in that company (a
// company adds only itself); a device may have all of the account's companies, or only some. Every switch asks again:
// the M-Pin of the company switched to, or the account's password for the registered company and for a company this
// device has no M-Pin for yet (a company just registered, or a new device), which is then added from inside it. Signing in with the password starts in the registered company; when the
// company worked in last is another one this device has an M-Pin for, the app asks for it at once (resume). The
// account itself (registering companies, backups) is for a sign-in that proved the account: the password, or the
// registered company's M-Pin (Session.Home).
const maxFirms = 5

// Firm is one of an account's firms as the account menu lists it.
type Firm struct {
	ID       string `json:"id"`
	Name     string `json:"name"`
	Username string `json:"username,omitempty"`
	GSTIN    string `json:"gstin"`
	City  string `json:"city"`
	Main  bool   `json:"main"` // the company the account registered: it also opens with the password
	Pin   bool   `json:"pin"`  // this device keeps an M-Pin for it, so the switch can ask for it
	// Password: it has a password of its own (privacy.go), with which the account's email signs in straight to it.
	// Private: it is off the company switch (listed only while working in it) and has no M-Pin.
	Password bool `json:"password"`
	Private  bool `json:"private"`
}

// dropFirmPasswords takes the passwords firms had before they were locked with M-Pins, once at start-up.
func (a *App) dropFirmPasswords(ctx context.Context) {
	res, err := a.db.Collection("companies").UpdateMany(ctx, bson.M{"pwd_h": bson.M{"$exists": true}}, bson.M{"$unset": bson.M{"pwd_h": ""}})
	if err != nil {
		log.Printf("firms: removing the old firm passwords failed: %v", err)
	} else if res.ModifiedCount > 0 {
		log.Printf("firms: %d firm passwords removed", res.ModifiedCount)
	}
}

// firmIDs is every company the account runs, the registered one first.
func firmIDs(u User) []string { return append([]string{u.TenantID}, u.Firms...) }

// firmCompanies reads the account's companies in order, the registered one first, with what the menu shows. A team
// member's account has its one company.
func (a *App) firmCompanies(ctx context.Context, u User) ([]Company, error) {
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": firmIDs(u)}}, options.Find().SetProjection(bson.M{"name": 1, "uname": 1, "gstin": 1, "city": 1, "priv": 1, "fpw_h": 1}))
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

// accountPassword checks the account's password, the one password an account has.
func accountPassword(u User, password string) bool {
	return password != "" && len(password) <= 72 && bcrypt.CompareHashAndPassword([]byte(u.PasswordHash), []byte(password)) == nil
}

// fullAccess: the sign-in proved the account (its password, or the registered company's M-Pin), so it may act for
// the whole account. Working in the registered company proves it, as every switch there asks for one of them.
func fullAccess(c *gin.Context) bool {
	s, _ := c.MustGet("session").(Session)
	return s.Home || s.TenantID == actor(c).TenantID
}

// firmList is the account's firms for the menu: an owner's, in order, with which this device keeps an M-Pin for; a
// team member works in one company and has none.
func (a *App) firmList(ctx context.Context, u User, s Session) []Firm {
	out := []Firm{}
	if u.Role != "owner" {
		return out
	}
	rows, err := a.firmCompanies(ctx, u)
	if err != nil {
		return out
	}
	pins := a.devicePins(ctx, u.ID, s.Device)
	for _, f := range rows {
		// A private company is listed only while the session works in it.
		if f.Private && f.ID != s.TenantID {
			continue
		}
		_, pin := pins[f.ID]
		out = append(out, Firm{ID: f.ID, Name: f.Name, Username: f.Username, GSTIN: f.GSTIN, City: f.City, Main: f.ID == u.TenantID, Pin: pin && !f.Private, Password: f.FirmPassword != "", Private: f.Private})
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

// firmNewPurpose ties a code to registering a company on this account.
const firmNewPurpose = "firm-new"

// createFirm: POST /firms, another company registered on the owner's account from Settings → Companies, with its
// own business details, what it works in (gold, silver or general, as on registering: worksInSettings) and its own
// password (privacy.go). Two steps, one address: the details and password alone are checked and email a code to the
// account; with the code they register it. It starts with no records; the owner switches to it with the account's
// password and adds it to the device with an M-Pin, and the account's email with its own password signs in straight to it.
func (a *App) createFirm(c *gin.Context) {
	u := actor(c)
	if u.Role != "owner" {
		fail(c, 403, "Only the owner of the account can register another company")
		return
	}
	if !fullAccess(c) {
		fail(c, 403, "Switch to the company you registered (its M-Pin or your account's password) to register another company")
		return
	}
	var in struct {
		Company
		Username string    `json:"username"`
		CountBy  string    `json:"countBy"` // General only: g, kg or pcs; blank: the industry's
		GST      *GSTSetup `json:"gst"`
		Password string    `json:"password"`
		Code     string    `json:"code"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid company details", err)
		return
	}
	in.Username = strings.ToLower(strings.TrimSpace(in.Username))
	if !usernamePattern.MatchString(in.Username) {
		fail(c, 400, usernameRule)
		return
	}
	firm, msg := cleanCompany(Company{Name: in.Name, BusinessType: in.BusinessType, Email: in.Email, Phone: in.Phone, Address: in.Address, City: in.City, State: in.State, Pincode: in.Pincode, GSTIN: in.GSTIN, PAN: in.PAN})
	bornMigrated(&firm)
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	// Its industry and what it works in, as a company registered on its own chooses.
	if msg = startIndustry(&firm, in.Industry, in.WorksIn, in.CountBy, in.GST); msg != "" {
		fail(c, 400, msg)
		return
	}
	if len(firmIDs(u)) >= maxFirms {
		fail(c, 409, fmt.Sprintf("An account can run up to %d companies", maxFirms))
		return
	}
	if !a.roomForFirm(c, len(firmIDs(u))) {
		return
	}
	ctx := c.Request.Context()
	if words, err := a.taken(ctx, in.Username, "", firm.GSTIN); err != nil {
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
	if !validPassword(in.Password) {
		fail(c, 400, "Give the company a password of 8 to 72 characters")
		return
	}
	if a.passwordTaken(ctx, u, "", in.Password) {
		fail(c, 409, "Your account or another of its companies has this password. Each company needs its own.")
		return
	}
	if strings.TrimSpace(in.Code) == "" {
		a.mailCode(c, firmNewPurpose, u.Email)
		return
	}
	if err := a.checkOTP(ctx, firmNewPurpose, u.Email, in.Code); err != nil {
		operationError(c, err)
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), bcrypt.DefaultCost)
	if err != nil {
		fail(c, 500, "Could not set the password")
		return
	}
	slug, err := a.freeSlug(ctx, firm.Name)
	if err != nil {
		dbError(c, err)
		return
	}
	firm.ID, firm.Slug, firm.Username, firm.Currency, firm.CreatedAt, firm.Owner, firm.FirmPassword = uuid.NewString(), slug, in.Username, "INR", time.Now().UTC(), u.ID, string(hash)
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
		logged := firm
		logged.FirmPassword = "" // the log keeps that it has one, never its hash
		return a.auditChange(ctx, c, "created firm", "companies", firm.ID, firm.Name+" added to "+u.Name+"'s account, with its own password", nil, logged)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetUser(ctx, u.ID)
	a.hotCompanies.forget(firm.ID)
	// Invoices other businesses made toward its GSTIN wait for it, as for a newly registered company.
	a.claimed(ctx, firm)
	a.linkAnnexUserByPhone(ctx, firm, firm.Username)
	_ = a.ensureSelfEmployee(ctx, firm.ID)
	a.spawn("firm registered email", func() {
		if e := a.mail(u.Email, firm.Name+" is on your AnnexOne account", firm.Name+" (username "+firm.Username+") was registered on your AnnexOne account on "+dayLabel(firm.CreatedAt)+". It opens with its username "+firm.Username+" or your email and its own password.\r\n\r\nIf you did not do this, sign in and change your password at once.\r\n"); e != nil {
			log.Printf("firm registered email to %s failed: %v", u.Email, e)
		}
	})
	ok(c, 201, firm.Name+" registered. Switch to it with its own password, add it to this device with an M-Pin under Settings → Devices, or sign in directly with "+firm.Username+" or your email.", firm)
}

// firmToDelete checks a company may be deleted from the account (Settings → Companies → Delete): one the owner added,
// never the registered company (it goes only with the account: Your account → Delete account), never the one this
// session works in, and only from a sign-in that proved the account.
func (a *App) firmToDelete(c *gin.Context) (Company, bool) {
	u, id := actor(c), c.Param("id")
	switch {
	case u.Role != "owner":
		fail(c, 403, "Only the owner of the account can delete a company")
	case id == u.TenantID:
		fail(c, 409, "The company you registered goes only with your account: Settings → Your account → Delete account")
	case !slices.Contains(u.Firms, id):
		fail(c, 404, "This company is not on your account")
	case !fullAccess(c):
		fail(c, 403, "Switch to the company you registered (its M-Pin or your account's password) to delete a company")
	case c.MustGet("session").(Session).TenantID == id:
		fail(c, 409, "You are working in this company: switch to another one first")
	default:
		var company Company
		if err := a.readCompany(c.Request.Context(), id, &company); err != nil {
			dbError(c, err)
			return Company{}, false
		}
		return company, true
	}
	return Company{}, false
}

// firmCodePurpose ties a deletion code to one company, so a code asked for one cannot delete another.
func firmCodePurpose(id string) string { return "firm-delete:" + id }

// deleteFirmCode: POST /firms/:id/delete {password}, step one: the account's password is right, so a code for step two
// goes to the account's email.
func (a *App) deleteFirmCode(c *gin.Context) {
	company, found := a.firmToDelete(c)
	if !found {
		return
	}
	var in struct {
		Password string `json:"password"`
	}
	if c.ShouldBindJSON(&in) != nil || !a.passwordIs(c, in.Password) {
		if !c.IsAborted() {
			fail(c, 400, "Enter your password")
		}
		return
	}
	a.mailCode(c, firmCodePurpose(company.ID), actor(c).Email)
}

// deleteFirm: POST /firms/:id/delete {password, code}, step two: the password again and the emailed code. The company
// leaves the account at once and is deleted for good in the background: its records, team, M-Pins, files and backups
// (deleteCompany). It cannot be undone; root's whole-database backups are the only copy left.
func (a *App) deleteFirm(c *gin.Context) {
	company, found := a.firmToDelete(c)
	if !found {
		return
	}
	var in struct {
		Password string `json:"password"`
		Code     string `json:"code"`
	}
	if c.ShouldBindJSON(&in) != nil || !a.passwordIs(c, in.Password) {
		if !c.IsAborted() {
			fail(c, 400, "Enter your password and the emailed code")
		}
		return
	}
	ctx, u := c.Request.Context(), actor(c)
	if err := a.checkOTP(ctx, firmCodePurpose(company.ID), u.Email, in.Code); err != nil {
		operationError(c, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	err := a.tx(ctx, func(ctx context.Context) error {
		res, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, "firms": company.ID}, bson.M{"$pull": bson.M{"firms": company.ID}})
		if e != nil {
			return e
		}
		if res.ModifiedCount != 1 {
			return businessError("This company is no longer on your account")
		}
		// Signing in again must not try to start in it.
		if _, e = a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, "last_tid": company.ID}, bson.M{"$unset": bson.M{"last_tid": ""}}); e != nil {
			return e
		}
		if _, e = a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": company.ID, "own": u.ID}, bson.M{"$set": bson.M{"del_at": now}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted firm", "companies", company.ID, company.Name+" deleted from "+u.Name+"'s account", company, map[string]any{"deleteAt": now})
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetUser(ctx, u.ID)
	a.hotCompanies.forget(company.ID)
	a.spawn("firm deletion", func() {
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Minute)
		defer cancel()
		if e := a.deleteCompany(ctx, company.ID); e != nil {
			log.Printf("firm deletion of %s failed; the hourly account deletion retries it: %v", company.ID, e)
		}
	})
	a.spawn("firm deletion email", func() {
		body := company.Name + " was deleted from your AnnexOne account on " + dayLabel(now) + ", with all its records, team, files and backups.\r\n\r\nIf you did not do this, sign in and change your password at once.\r\n"
		if e := a.mail(u.Email, company.Name+" was deleted from AnnexOne", body); e != nil {
			log.Printf("firm deletion email to %s failed: %v", u.Email, e)
		}
	})
	ok(c, 200, company.Name+" is deleted with all its data", nil)
}

// saveSession writes a changed session back over the one this request runs in, keeping its time left.
func (a *App) saveSession(ctx context.Context, c *gin.Context, s Session) error {
	data, err := json.Marshal(s)
	if err == nil {
		key := c.GetString("sessionKey")
		err = a.redis.SetArgs(ctx, key, data, redis.SetArgs{KeepTTL: true, Mode: "XX"}).Err()
		if err == nil {
			a.hotSessions.forget(key)
			c.Set("session", s)
		}
	}
	return err
}

// switchFirm: POST /firms/:id/switch {mpin, nonce, sig} or {password}, the session works in another of the account's
// companies from now on. Every switch asks: the M-Pin this device keeps for the company (signed with the device key;
// 422 on a wrong one, never 401, which would sign out), or the account's password for the registered company and for
// a company this device keeps no M-Pin for. The account remembers it as the company to start in.
func (a *App) switchFirm(c *gin.Context) {
	u := actor(c)
	id := c.Param("id")
	if u.Role != "owner" || !slices.Contains(firmIDs(u), id) {
		fail(c, 404, "This company is not on your account")
		return
	}
	var in struct {
		PinTry
		Password string `json:"password"` // the account's, for the registered company only
	}
	_ = c.ShouldBindJSON(&in)
	ctx, s := c.Request.Context(), c.MustGet("session").(Session)
	if id == s.TenantID {
		fail(c, 409, "You are already working in this company")
		return
	}
	var company Company
	if err := a.readCompany(ctx, id, &company); err != nil {
		dbError(c, err)
		return
	}
	if company.Private {
		fail(c, 423, company.Name+" is private: sign out, then sign in with its own password")
		return
	}
	// A company this device has no M-Pin for yet opens with the account's password, so a company just registered (or
	// a new device) is reached at once and adds its M-Pin from inside (setPin).
	_, hasPin := a.devicePins(ctx, u.ID, s.Device)[id]
	// proved: this switch proved the account, as the registered company's M-Pin or the account's own password does.
	// A firm's M-Pin or its own password proves only that firm; a password sent beside an M-Pin is never read, so it
	// proves nothing either (it used to: any text there gave the session the whole account).
	proved := id == u.TenantID
	switch {
	case in.Pin != "":
		if s.Device == "" || deviceOf(c) != s.Device {
			fail(c, 409, "Sign out and in again on this device first")
			return
		}
		p, opened := a.pinCheck(c, s.Device, id, "switch", in.PinTry, 422)
		if !opened {
			return
		}
		if p.UserID != u.ID {
			a.dropPin(c, p, "")
			fail(c, 410, "This M-Pin belongs to another account and is removed. Add "+company.Name+" to this device again.")
			return
		}
	case in.Password != "" && (id == u.TenantID || !hasPin):
		fails := failKey(c.ClientIP(), "firm:"+u.ID)
		if a.lockedOut(ctx, fails) {
			fail(c, 429, "Too many wrong passwords. Try again in 15 minutes.")
			return
		}
		validPass := false
		wrongMsg := "That is not the password of " + company.Name
		if id == u.TenantID {
			validPass = accountPassword(a.withHash(ctx, u), in.Password)
			wrongMsg = "That is not your account's password"
		} else if company.FirmPassword != "" {
			// The firm's own password opens the firm alone (privacy.go).
			validPass = len(in.Password) <= 72 && bcrypt.CompareHashAndPassword([]byte(company.FirmPassword), []byte(in.Password)) == nil
		} else {
			// Legacy firm added before every firm held a mandatory password: still verify owner account password.
			validPass = accountPassword(a.withHash(ctx, u), in.Password)
			proved = validPass
		}
		if !validPass {
			a.countFail(ctx, fails)
			fail(c, 422, wrongMsg)
			return
		}
		_ = a.redis.Del(ctx, fails).Err()
	case id == u.TenantID:
		fail(c, 423, company.Name+" opens with its M-Pin on this device or your account's password.")
		return
	case !hasPin:
		fail(c, 423, company.Name+" is not on this device yet: it opens with your account's password.")
		return
	default:
		fail(c, 423, "Enter the M-Pin of "+company.Name+" to switch to it.")
		return
	}
	s.TenantID = id
	// The account's password proves the account, as in the registered company; a session that proved it before keeps that.
	if proved {
		s.Home = true
	}
	if err := a.saveSession(ctx, c, s); err != nil {
		fail(c, 503, "Could not switch company; try again")
		return
	}
	// The next sign-in starts here.
	if _, err := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, bson.M{"$set": bson.M{"last_tid": id}}); err != nil {
		log.Printf("switch: could not remember the company of %s: %v", u.ID, err)
	}
	a.forgetUser(ctx, u.ID)
	a.hotCompanies.forget(company.ID)
	if err := a.auditChange(ctx, c, "switched firm", "companies", id, u.Name+" started working in "+company.Name, nil, map[string]any{"companyId": id}); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": "Working in " + company.Name, "user": u, "company": company, "csrfToken": s.CSRF, "root": a.isRoot(u), "firms": a.firmList(ctx, u, s), "access": a.accessReply(ctx, company.ID)})
}
