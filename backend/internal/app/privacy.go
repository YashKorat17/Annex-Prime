package app

import (
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"log"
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

// Company privacy (Settings → Companies), since v1.17.
//
//   - A firm's own password. Each company the owner added may have a password of its own (Company.FirmPassword), set
//     with the account's password. The account's email (or username) with that password signs in straight to the firm;
//     with the account's password it opens the registered company, as before. So one email has a password per company.
//     No two of the account's passwords may be the same, or a sign-in could not tell which company it opens.
//   - Private. A private company is left off the company switch of every other company and off the M-Pin lists, and has
//     no M-Pin: it opens only by signing in with its own password (the registered company: the account's). It opens on
//     one device at a time: a sign-in to it on another device signs the first one out of it.
//   - Devices. A private company opens on any device, one at a time; on selected devices only, picked from those that
//     signed in to it lately; or only on this device, the one it was set from (Company.DevMode, AllowDevices). From any
//     other device the right password is refused.
//
// Signing in to a firm with its password does not prove the account (Session.Home stays false), as an M-Pin of a firm.

// PrivDevice is a device that signed in to a private company lately, for Settings → Companies to pick the only one.
type PrivDevice struct {
	ID   string    `bson:"id" json:"-"` // the deviceID
	Name string    `bson:"name" json:"name"`
	At   time.Time `bson:"at" json:"at"`
}

// The devices a private company remembers, newest first.
const maxPrivDevices = 10

// devRef names a device to the page without its ID.
func devRef(device string) string {
	sum := sha256.Sum256([]byte("priv-device:" + device))
	return hex.EncodeToString(sum[:8])
}

// FirmPrivacy is what Settings → Companies shows of the company the session works in.
type FirmPrivacy struct {
	Private  bool             `json:"private"`
	Password bool             `json:"password"` // the company has a password of its own (the registered one: the account's)
	Mode     string           `json:"mode"`     // any, selected or this
	Selected []string         `json:"selected"` // refs of the devices it opens on (selected, this)
	Devices  []privDeviceView `json:"devices"`
}

// deviceMode is which devices a company opens on, and those devices: an OnlyDevice of before v1.21 is one selected.
func deviceMode(company Company) (string, []string) {
	switch {
	case company.DevMode == "selected" || company.DevMode == "this":
		return company.DevMode, company.AllowDevices
	case company.OnlyDevice != "":
		return "selected", []string{company.OnlyDevice}
	}
	return "any", nil
}

type privDeviceView struct {
	Ref     string    `json:"ref"`
	Name    string    `json:"name"`
	At      time.Time `json:"at"`
	Current bool      `json:"current"`
	Blocked bool      `json:"blocked,omitempty"`
}

func privacyOf(company Company, main bool, device string) FirmPrivacy {
	out := FirmPrivacy{Private: company.Private, Password: main || company.FirmPassword != "", Selected: []string{}, Devices: []privDeviceView{}}
	mode, allowed := deviceMode(company)
	out.Mode = mode
	for _, d := range allowed {
		out.Selected = append(out.Selected, devRef(d))
	}
	for _, d := range company.PrivDevices {
		out.Devices = append(out.Devices, privDeviceView{Ref: devRef(d.ID), Name: d.Name, At: d.At, Current: d.ID == device, Blocked: slices.Contains(company.BlockedDevices, d.ID)})
	}
	return out
}

// firmByPassword finds the firm of the owner's account whose own password this is.
func (a *App) firmByPassword(ctx context.Context, u User, password string) (Company, bool) {
	if u.Role != "owner" || len(u.Firms) == 0 || password == "" || len(password) > 72 {
		return Company{}, false
	}
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": u.Firms}, "fpw_h": bson.M{"$exists": true}}, options.Find().SetProjection(bson.M{"fpw_h": 1}))
	if err != nil {
		return Company{}, false
	}
	var rows []Company
	if cur.All(ctx, &rows) != nil {
		return Company{}, false
	}
	for _, f := range rows {
		if f.FirmPassword != "" && bcrypt.CompareHashAndPassword([]byte(f.FirmPassword), []byte(password)) == nil {
			var company Company
			if a.readCompany(ctx, f.ID, &company) == nil {
				return company, true
			}
		}
	}
	return Company{}, false
}

// passwordTaken says a new company password is one the account already has on another company:
// the primary company's password (when checking an added firm), or any other firm's password.
func (a *App) passwordTaken(ctx context.Context, u User, firm, password string) bool {
	if firm != u.TenantID && accountPassword(a.withHash(ctx, u), password) {
		return true
	}
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": u.Firms, "$ne": firm}, "fpw_h": bson.M{"$exists": true}}, options.Find().SetProjection(bson.M{"fpw_h": 1}))
	if err != nil {
		return false
	}
	var rows []Company
	if cur.All(ctx, &rows) != nil {
		return false
	}
	return slices.ContainsFunc(rows, func(f Company) bool {
		return bcrypt.CompareHashAndPassword([]byte(f.FirmPassword), []byte(password)) == nil
	})
}

const (
	privReqTTL   = 5 * time.Minute
	privReqLimit = 20
)

type privLoginRequest struct {
	ID          string    `json:"id"`
	Secret      string    `json:"secret,omitempty"`
	CompanyID   string    `json:"companyId"`
	CompanyName string    `json:"companyName"`
	UserID      string    `json:"userId"`
	OwnerTenant string    `json:"ownerTenant,omitempty"`
	DeviceID    string    `json:"deviceId,omitempty"`
	DeviceRef   string    `json:"deviceRef"`
	DeviceName  string    `json:"deviceName"`
	Home        bool      `json:"home"`
	Keep        bool      `json:"keep"`
	Status      string    `json:"status"` // "pending", "accepted", "blocked"
	At          time.Time `json:"at"`
}

func privReqKey(id string) string        { return "priv:req:" + id }
func privCompReqsKey(cid string) string { return "priv:reqs:" + cid }

func (a *App) privOwnerTenant(ctx context.Context, u User, company Company) string {
	if u.ID != "" && u.TenantID != "" && u.Role == "owner" {
		return u.TenantID
	}
	if company.Owner != "" {
		var owner User
		if a.db.Collection("users").FindOne(ctx, bson.M{"_id": company.Owner}, options.FindOne().SetProjection(bson.M{"tid": 1})).Decode(&owner) == nil && owner.TenantID != "" {
			return owner.TenantID
		}
	}
	return company.ID
}

func (a *App) notifyPrivRequests(companyID, ownerTenant string) {
	a.changed(companyID, "priv-requests", "")
	if ownerTenant != "" && ownerTenant != companyID {
		a.changed(ownerTenant, "priv-requests", "")
	}
}

// privateGate: a private company held to selected devices requests live approval from already-signed-in tabs when an
// unselected device logs in with ID and password (unless blocked); "this" refuses all other devices directly.
func (a *App) privateGate(c *gin.Context, u User, company Company, home, keep bool) bool {
	mode, allowed := deviceMode(company)
	dev := a.deviceID(c)
	if !company.Private || mode == "any" || slices.Contains(allowed, dev) {
		return true
	}
	if mode == "this" {
		log.Printf("private company %s: a sign-in from another device was refused", company.ID)
		fail(c, 403, company.Name+" opens only on the one device chosen for it under Settings → Companies")
		return false
	}
	if slices.Contains(company.BlockedDevices, dev) {
		log.Printf("private company %s: a blocked device tried to sign in", company.ID)
		fail(c, 403, company.Name+" blocked this device from signing in")
		return false
	}
	ctx := c.Request.Context()
	ownerTenant := a.privOwnerTenant(ctx, u, company)
	req := privLoginRequest{
		ID:          uuid.NewString(),
		Secret:      randomToken(),
		CompanyID:   company.ID,
		CompanyName: company.Name,
		UserID:      u.ID,
		OwnerTenant: ownerTenant,
		DeviceID:    dev,
		DeviceRef:   devRef(dev),
		DeviceName:  deviceName(c.Request.UserAgent()),
		Home:        home,
		Keep:        keep,
		Status:      "pending",
		At:          time.Now().UTC(),
	}
	raw, err := json.Marshal(req)
	if err != nil {
		fail(c, 500, "Could not start device approval")
		return false
	}
	if err := a.redis.Set(ctx, privReqKey(req.ID), raw, privReqTTL).Err(); err != nil {
		dbError(c, err)
		return false
	}
	_ = a.redis.SAdd(ctx, privCompReqsKey(company.ID), req.ID).Err()
	_ = a.redis.Expire(ctx, privCompReqsKey(company.ID), privReqTTL).Err()
	a.notifyPrivRequests(company.ID, ownerTenant)
	c.JSON(202, gin.H{
		"approvalRequired": true,
		"requestId":        req.ID,
		"secret":           req.Secret,
		"companyName":      company.Name,
		"deviceName":       req.DeviceName,
		"message":          "Login approval requested on signed-in devices",
	})
	return false
}

// privateSignedIn runs once a session starts in a private company: the person's other sessions in it end (one device at
// a time, unless it opens on selected devices) and the device is remembered for Settings → Companies.
func (a *App) privateSignedIn(ctx context.Context, u User, company Company, keep string, s Session) {
	// The devices selected for it may each stay signed in; on any device it is open on one at a time.
	if mode, _ := deviceMode(company); mode != "selected" {
		if err := a.endSessionsIn(ctx, u.ID, company.ID, keep, ""); err != nil {
			log.Printf("private company %s: signing out the other devices failed: %v", company.ID, err)
		}
	}
	if s.Device == "" {
		return
	}
	list := slices.DeleteFunc(slices.Clone(company.PrivDevices), func(d PrivDevice) bool { return d.ID == s.Device })
	list = append([]PrivDevice{{ID: s.Device, Name: deviceName(s.Agent), At: s.At}}, list...)
	if len(list) > maxPrivDevices {
		list = list[:maxPrivDevices]
	}
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": company.ID}, bson.M{"$set": bson.M{"priv_dev": list}}); err != nil {
		log.Printf("private company %s: remembering the device failed: %v", company.ID, err)
	}
}

// endSessionsIn signs a person out of one company everywhere but the session keep; with device set, only the
// sessions on other devices than it.
func (a *App) endSessionsIn(ctx context.Context, userID, tid, keep, device string) error {
	sessions, err := a.sessionsOf(ctx, userID)
	if err != nil {
		return err
	}
	ended := []string{}
	for key, s := range sessions {
		if key != keep && s.TenantID == tid && (device == "" || s.Device != device) {
			ended = append(ended, key)
		}
	}
	if len(ended) == 0 {
		return nil
	}
	if err = a.redis.SRem(ctx, userSessionsKey(userID), ended).Err(); err != nil {
		return err
	}
	return a.redis.Del(ctx, ended...).Err()
}

// privacyAccess: the owner changes a company's password or privacy from the company itself, or from a sign-in that
// proved the account; the account's password confirms it.
func (a *App) privacyAccess(c *gin.Context, account string) (Company, bool) {
	u, id := actor(c), c.Param("id")
	s := c.MustGet("session").(Session)
	if u.Role != "owner" {
		fail(c, 403, "Only the owner of the account can change this")
		return Company{}, false
	}
	if id != s.TenantID && !fullAccess(c) {
		fail(c, 403, "Switch to that company, or to the company you registered, to change this")
		return Company{}, false
	}
	if !a.passwordIs(c, account) {
		return Company{}, false
	}
	var company Company
	if err := a.readCompany(c.Request.Context(), id, &company); err != nil {
		dbError(c, err)
		return Company{}, false
	}
	return company, true
}

// firmPassword: POST /firms/:id/password {account, password}, gives a firm a password of its own, changes it, or with no
// password takes it away (a private firm keeps one). The registered company's password is the account's.
func (a *App) firmPassword(c *gin.Context) {
	var in struct {
		Account  string `json:"account"`
		Password string `json:"password"`
	}
	if c.ShouldBindJSON(&in) != nil {
		fail(c, 400, "Enter your account's password and the company's new password")
		return
	}
	u, ctx := actor(c), c.Request.Context()
	if c.Param("id") == u.TenantID {
		fail(c, 409, "The company you registered opens with your account's password: change it under Settings → Your account")
		return
	}
	company, found := a.privacyAccess(c, in.Account)
	if !found {
		return
	}
	update, words := bson.M{}, ""
	if in.Password == "" {
		fail(c, 409, "Every company needs its own password. Choose a new password of 8 to 72 characters.")
		return
	}
	if !validPassword(in.Password) {
		fail(c, 400, "A password is 8 to 72 characters")
		return
	}
	if company.FirmPassword != "" && bcrypt.CompareHashAndPassword([]byte(company.FirmPassword), []byte(in.Password)) == nil {
		fail(c, 409, "Choose a new password different from the current password of "+company.Name)
		return
	}
	if a.passwordTaken(ctx, u, company.ID, in.Password) {
		fail(c, 409, "Your account or another of its companies has this password. Each company needs its own.")
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), bcrypt.DefaultCost)
	if err != nil {
		fail(c, 500, "Could not set the password")
		return
	}
	update, words = bson.M{"$set": bson.M{"fpw_h": string(hash)}}, company.Name+" opens with its own password now"
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": company.ID}, update); err != nil {
		dbError(c, err)
		return
	}
	// A changed password signs the company out on the other devices.
	if err := a.endSessionsIn(ctx, u.ID, company.ID, c.GetString("sessionKey"), ""); err != nil {
		log.Printf("firm password: signing out %s failed: %v", company.ID, err)
	}
	if err := a.auditChange(ctx, c, "changed firm password", "companies", company.ID, words, map[string]any{"password": company.FirmPassword != ""}, map[string]any{"password": in.Password != ""}); err != nil {
		dbError(c, err)
		return
	}
	a.spawn("firm password email", func() {
		if e := a.mail(u.Email, "The password of "+company.Name+" changed", words+", on "+dayLabel(time.Now())+".\r\n\r\nIf you did not do this, sign in and change your password at once.\r\n"); e != nil {
			log.Printf("firm password email to %s failed: %v", u.Email, e)
		}
	})
	a.forgetUser(ctx, u.ID)
	ok(c, 200, words, gin.H{"firms": a.firmList(ctx, u, c.MustGet("session").(Session))})
}

// firmPrivacy: POST /firms/:id/privacy {account, private, mode, selected}: makes a company private or not, and says which
// devices a private one opens on: mode any (one at a time), selected (the refs of devices it remembers) or this (this one).
func (a *App) firmPrivacy(c *gin.Context) {
	var in struct {
		Account  string   `json:"account"`
		Private  bool     `json:"private"`
		Mode     string   `json:"mode"`
		Selected []string `json:"selected"`
	}
	if c.ShouldBindJSON(&in) != nil || len(in.Selected) > maxPrivDevices {
		fail(c, 400, "Enter your account's password")
		return
	}
	if !slices.Contains([]string{"", "any", "selected", "this"}, in.Mode) {
		fail(c, 400, "Choose any device, selected devices or only this device")
		return
	}
	company, found := a.privacyAccess(c, in.Account)
	if !found {
		return
	}
	u, s, ctx := actor(c), c.MustGet("session").(Session), c.Request.Context()
	main := company.ID == u.TenantID
	if in.Private && !main && company.FirmPassword == "" {
		fail(c, 409, "Give "+company.Name+" a password of its own first: a private company opens with nothing else")
		return
	}
	if !in.Private && company.Private && s.TenantID != company.ID {
		fail(c, 403, "Sign in to "+company.Name+" to make it open to the company switch again")
		return
	}
	mode, allowed := "", []string{}
	switch {
	case !in.Private || in.Mode == "" || in.Mode == "any":
	case in.Mode == "this":
		this := s.Device
		if this == "" || deviceOf(c) != this {
			fail(c, 409, "Sign out and in again on this device first")
			return
		}
		mode, allowed = "this", []string{this}
	default:
		for _, ref := range in.Selected {
			i := slices.IndexFunc(company.PrivDevices, func(d PrivDevice) bool { return devRef(d.ID) == ref })
			if i < 0 {
				fail(c, 404, "A device you picked has not signed in to "+company.Name+" lately")
				return
			}
			if !slices.Contains(allowed, company.PrivDevices[i].ID) {
				allowed = append(allowed, company.PrivDevices[i].ID)
			}
		}
		if len(allowed) == 0 {
			fail(c, 400, "Select at least one device")
			return
		}
		mode = "selected"
	}
	update := bson.M{"$set": bson.M{"priv": in.Private, "dev_mode": mode, "allow_dev": allowed}, "$unset": bson.M{"only_dev": ""}}
	if mode == "selected" && len(allowed) > 0 {
		update["$pull"] = bson.M{"block_dev": bson.M{"$in": allowed}}
	}
	if mode == "" {
		update = bson.M{"$set": bson.M{"priv": in.Private}, "$unset": bson.M{"only_dev": "", "dev_mode": "", "allow_dev": ""}}
	}
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": company.ID}, update); err != nil {
		dbError(c, err)
		return
	}
	if in.Private {
		// No M-Pin opens it, and it is open on one device at a time: the one chosen, or this one.
		if _, err := a.db.Collection("mpins").DeleteMany(ctx, bson.M{"tid": company.ID}); err != nil {
			log.Printf("private company %s: removing its M-Pins failed: %v", company.ID, err)
		}
		keep := ""
		if s.TenantID == company.ID && (mode == "" || slices.Contains(allowed, s.Device)) {
			keep = c.GetString("sessionKey")
		}
		if err := a.endSessionsIn(ctx, u.ID, company.ID, keep, ""); err != nil {
			log.Printf("private company %s: signing out the other devices failed: %v", company.ID, err)
		}
		if s.TenantID == company.ID && keep == "" {
			// This session left it: it ends as the others did, so the page signs out.
			_ = a.redis.Del(ctx, c.GetString("sessionKey")).Err()
		}
	}
	words := company.Name + " is open to the company switch and M-Pins"
	if in.Private {
		words = company.Name + " is private: it opens only with its password, on one device at a time"
		switch mode {
		case "this":
			words += ", and only on this device"
		case "selected":
			words += fmt.Sprintf(", and only on the %d devices selected", len(allowed))
			if len(allowed) == 1 {
				words = company.Name + " is private: it opens only with its password, and only on the device selected"
			}
		}
	}
	oldMode, _ := deviceMode(company)
	if err := a.auditChange(ctx, c, "changed firm privacy", "companies", company.ID, words, map[string]any{"private": company.Private, "devices": oldMode}, map[string]any{"private": in.Private, "devices": cmpOr(mode, "any")}); err != nil {
		dbError(c, err)
		return
	}
	a.changed(company.ID, "devices", "")
	a.forgetUser(ctx, u.ID)
	company.Private, company.OnlyDevice, company.DevMode, company.AllowDevices = in.Private, "", mode, allowed
	if mode == "selected" {
		company.BlockedDevices = slices.DeleteFunc(slices.Clone(company.BlockedDevices), func(id string) bool { return slices.Contains(allowed, id) })
	}
	ok(c, 200, words, gin.H{"privacy": privacyOf(company, main, s.Device), "firms": a.firmList(ctx, u, s)})
}

// firmUnblockDevice: POST /firms/:id/unblock {account, ref} clears a previously blocked device so it can request access again.
func (a *App) firmUnblockDevice(c *gin.Context) {
	var in struct {
		Account string `json:"account"`
		Ref     string `json:"ref"`
	}
	if c.ShouldBindJSON(&in) != nil || strings.TrimSpace(in.Ref) == "" {
		fail(c, 400, "Send your account password and device reference")
		return
	}
	company, found := a.privacyAccess(c, in.Account)
	if !found {
		return
	}
	ctx := c.Request.Context()
	u, s := actor(c), c.MustGet("session").(Session)
	var target string
	for _, d := range company.PrivDevices {
		if devRef(d.ID) == in.Ref {
			target = d.ID
			break
		}
	}
	if target == "" {
		for _, id := range company.BlockedDevices {
			if devRef(id) == in.Ref {
				target = id
				break
			}
		}
	}
	if target == "" {
		fail(c, 404, "Blocked device not found")
		return
	}
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": company.ID}, bson.M{"$pull": bson.M{"block_dev": target}}); err != nil {
		dbError(c, err)
		return
	}
	company.BlockedDevices = slices.DeleteFunc(slices.Clone(company.BlockedDevices), func(id string) bool { return id == target })
	a.changed(company.ID, "devices", "")
	ok(c, 200, "Device unblocked", gin.H{"privacy": privacyOf(company, company.ID == u.TenantID, s.Device)})
}

// listPrivacyRequests: GET /api/privacy/requests returns pending device login approvals for companies owned by actor(c).
func (a *App) listPrivacyRequests(c *gin.Context) {
	u := actor(c)
	if u.Role != "owner" {
		ok(c, 200, "No pending requests", []privLoginRequest{})
		return
	}
	ctx := c.Request.Context()
	out := []privLoginRequest{}
	for _, cid := range firmIDs(u) {
		ids, err := a.redis.SMembers(ctx, privCompReqsKey(cid)).Result()
		if err != nil {
			continue
		}
		for _, id := range ids {
			raw, err := a.redis.Get(ctx, privReqKey(id)).Bytes()
			if errors.Is(err, redis.Nil) {
				_ = a.redis.SRem(ctx, privCompReqsKey(cid), id).Err()
				continue
			} else if err != nil {
				continue
			}
			var req privLoginRequest
			if json.Unmarshal(raw, &req) != nil || req.Status != "pending" {
				continue
			}
			req.Secret = ""
			req.DeviceID = ""
			out = append(out, req)
		}
	}
	slices.SortFunc(out, func(x, y privLoginRequest) int { return y.At.Compare(x.At) })
	ok(c, 200, fmt.Sprintf("%d login requests", len(out)), out)
}

// decidePrivacyRequest: POST /api/privacy/requests/:id/decide {decision: "accept" | "block"}.
func (a *App) decidePrivacyRequest(c *gin.Context) {
	u := actor(c)
	if u.Role != "owner" {
		fail(c, 403, "Only the company owner can accept or block devices")
		return
	}
	var in struct {
		Decision string `json:"decision"`
	}
	if c.ShouldBindJSON(&in) != nil || (in.Decision != "accept" && in.Decision != "block") {
		fail(c, 400, "Choose accept or block")
		return
	}
	ctx, id := c.Request.Context(), c.Param("id")
	raw, err := a.redis.Get(ctx, privReqKey(id)).Bytes()
	if errors.Is(err, redis.Nil) {
		fail(c, 404, "This login request expired")
		return
	} else if err != nil {
		dbError(c, err)
		return
	}
	var req privLoginRequest
	if json.Unmarshal(raw, &req) != nil {
		fail(c, 404, "Invalid login request")
		return
	}
	if !slices.Contains(firmIDs(u), req.CompanyID) {
		fail(c, 403, "Not allowed for this company")
		return
	}
	if req.Status != "pending" {
		ok(c, 200, "Already handled", nil)
		return
	}
	var company Company
	if err := a.readCompany(ctx, req.CompanyID, &company); err != nil {
		dbError(c, err)
		return
	}
	devEntry := PrivDevice{ID: req.DeviceID, Name: req.DeviceName, At: time.Now().UTC()}
	list := slices.DeleteFunc(slices.Clone(company.PrivDevices), func(d PrivDevice) bool { return d.ID == req.DeviceID })
	list = append([]PrivDevice{devEntry}, list...)
	if len(list) > maxPrivDevices {
		list = list[:maxPrivDevices]
	}
	var upd bson.M
	msg := ""
	if in.Decision == "accept" {
		req.Status = "accepted"
		upd = bson.M{
			"$addToSet": bson.M{"allow_dev": req.DeviceID},
			"$pull":     bson.M{"block_dev": req.DeviceID},
			"$set":      bson.M{"priv_dev": list},
		}
		msg = req.DeviceName + " accepted for " + company.Name
		_ = a.auditChange(ctx, c, "accepted login device", "companies", company.ID, msg, nil, map[string]string{"device": req.DeviceName, "ref": req.DeviceRef})
	} else {
		req.Status = "blocked"
		upd = bson.M{
			"$addToSet": bson.M{"block_dev": req.DeviceID},
			"$pull":     bson.M{"allow_dev": req.DeviceID},
			"$set":      bson.M{"priv_dev": list},
		}
		msg = req.DeviceName + " blocked from " + company.Name
		_ = a.auditChange(ctx, c, "blocked login device", "companies", company.ID, msg, nil, map[string]string{"device": req.DeviceName, "ref": req.DeviceRef})
	}
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": company.ID}, upd); err != nil {
		dbError(c, err)
		return
	}
	if nextRaw, err := json.Marshal(req); err == nil {
		_ = a.redis.Set(ctx, privReqKey(req.ID), nextRaw, privReqTTL).Err()
	}
	_ = a.redis.SRem(ctx, privCompReqsKey(company.ID), req.ID).Err()
	a.changed(company.ID, "devices", "")
	a.notifyPrivRequests(company.ID, req.OwnerTenant)
	ok(c, 200, msg, nil)
}

// loginApproval: POST /api/auth/login-approval {requestId, secret} completes sign-in once the owner accepts the device.
func (a *App) loginApproval(c *gin.Context) {
	var in struct {
		RequestID string `json:"requestId"`
		Secret    string `json:"secret"`
	}
	if c.ShouldBindJSON(&in) != nil || strings.TrimSpace(in.RequestID) == "" || strings.TrimSpace(in.Secret) == "" {
		fail(c, 400, "Invalid login approval request")
		return
	}
	ctx := c.Request.Context()
	raw, err := a.redis.Get(ctx, privReqKey(in.RequestID)).Bytes()
	if errors.Is(err, redis.Nil) {
		fail(c, 410, "This login request expired. Try signing in again.")
		return
	} else if err != nil {
		dbError(c, err)
		return
	}
	var req privLoginRequest
	if json.Unmarshal(raw, &req) != nil {
		fail(c, 410, "This login request expired. Try signing in again.")
		return
	}
	if subtle.ConstantTimeCompare([]byte(req.Secret), []byte(in.Secret)) != 1 || req.DeviceID != a.deviceID(c) {
		fail(c, 403, "This device does not match the login request")
		return
	}
	switch req.Status {
	case "pending":
		c.JSON(202, gin.H{"approvalRequired": true, "status": "pending", "message": "Waiting for approval from an open tab"})
		return
	case "blocked":
		_ = a.redis.Del(ctx, privReqKey(req.ID)).Err()
		fail(c, 403, req.CompanyName+" blocked this device from signing in")
		return
	case "accepted":
		_ = a.redis.Del(ctx, privReqKey(req.ID)).Err()
		var u User
		if err := a.db.Collection("users").FindOne(ctx, bson.M{"_id": req.UserID}).Decode(&u); err != nil || !u.Active {
			fail(c, 401, "Account is not active")
			return
		}
		var company Company
		if err := a.readCompany(ctx, req.CompanyID, &company); err != nil {
			fail(c, 401, "Company not found")
			return
		}
		if mode, allowed := deviceMode(company); company.Private && mode == "selected" && !slices.Contains(allowed, req.DeviceID) {
			fail(c, 403, company.Name+" no longer permits this device")
			return
		}
		a.finishLogin(c, u, company, req.Home, req.Keep)
	default:
		fail(c, 410, "Login request is no longer active")
	}
}

// firmPrivacyOf: GET /firms/:id/privacy, the company's privacy as Settings → Companies shows it: the company the session
// works in, or any of the account's from a sign-in that proved the account.
func (a *App) firmPrivacyOf(c *gin.Context) {
	u, s, id := actor(c), c.MustGet("session").(Session), c.Param("id")
	if u.Role != "owner" || (id != s.TenantID && !fullAccess(c)) {
		fail(c, 403, "Only the owner of the account can see this")
		return
	}
	var company Company
	if err := a.readCompany(c.Request.Context(), id, &company); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Privacy of "+company.Name, privacyOf(company, id == u.TenantID, s.Device))
}
