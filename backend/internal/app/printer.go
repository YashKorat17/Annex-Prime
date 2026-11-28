package app

import (
	"cmp"
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net/http"
	"regexp"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

// AnnexOne Desktop signs in once (POST /api/desktop/login) with the email or username and password of the
// company's owner, an admin or a manager, and gets a printer token of its own: "apt_" and 64 hex characters. Only
// /api/desktop/* takes it (printerAuth): the session check of every other API (authenticate) takes the browser's
// 64-character session tokens and nothing else, so the printer token opens no other API, and a browser session
// opens nothing here. The computer's record keeps the token's SHA-256 (printing_devices.tok_h) and who signed it in.
// The token has no expiry: it ends when the app signs out, the computer is removed in Settings → Printing, the person
// who signed it in leaves the team or that role, or every session of theirs ends (a password reset; endPrinters).

const (
	printerTokenPrefix = "apt_"
	printerOnlineTTL   = 45 * time.Second
	printerPing        = 15 * time.Second
	// The app proves it is alive with its heartbeat: every `every` seconds (60 before 1.8, which sends none), and
	// the computer stays online for 2.5 beats after its last one. A stream alone is no proof: a computer that slept
	// or lost its network leaves its stream open on the server (and on Cloudflare in front of it) for many minutes,
	// and the server's pings still go out into that stream, so it showed online when it was not.
	printerBeatDefault = 60
	printerBeatMin     = 10
	printerBeatMax     = 120
	printerPending     = 24 * time.Hour // how long a job waits for its computer to come online
)

// printerRoles may sign AnnexOne Desktop in: it changes the company's layouts and receives its print jobs.
var printerRoles = []string{"owner", "admin", "manager"}

// installID is the app's own ID for its install on one computer, so signing in again there keeps its record.
var installID = regexp.MustCompile(`^[A-Za-z0-9-]{16,64}$`)

func printerTokenHash(token string) string {
	sum := sha256.Sum256([]byte(token))
	return hex.EncodeToString(sum[:])
}

// releaseScript ends a stream's online mark only while it is still that stream's: a stream that closes after its
// computer reconnected leaves the new one online.
var releaseScript = redis.NewScript(`if redis.call('GET',KEYS[1])==ARGV[1] then return redis.call('DEL',KEYS[1]) end return 0`)

// shortText is s on one line, at most n characters.
func shortText(s string, n int) string {
	r := []rune(strings.Join(strings.Fields(s), " "))
	if len(r) > n {
		r = r[:n]
	}
	return string(r)
}

// clipText is shortText with "…" where it cut, n characters in all.
func clipText(s string, n int) string {
	if t := shortText(s, n+1); len([]rune(t)) > n {
		return string([]rune(t)[:n-1]) + "…"
	} else {
		return t
	}
}

func printerUser(u User) gin.H {
	return gin.H{"id": u.ID, "name": u.Name, "username": u.Username, "email": u.Email, "role": u.Role}
}

func printerCompany(c Company) gin.H {
	return gin.H{"id": c.ID, "name": c.Name, "username": c.Username, "city": c.City}
}

// printerLogin: POST /api/desktop/login {login, password, clientId, name, hostname, os, version} signs the app in
// for the account's registered company and answers its printer token, once; the app keeps it.
func (a *App) printerLogin(c *gin.Context) {
	var in struct {
		Login    string `json:"login"`
		Password string `json:"password"`
		ClientID string `json:"clientId"`
		Name     string `json:"name"`
		Hostname string `json:"hostname"`
		OS       string `json:"os"`
		Version  string `json:"version"`
	}
	if c.ShouldBindJSON(&in) != nil || in.Password == "" || len(in.Password) > 72 || strings.TrimSpace(in.Login) == "" || len(in.Login) > 254 {
		fail(c, 400, "Enter your email or username, and your password")
		return
	}
	if !installID.MatchString(in.ClientID) {
		fail(c, 400, "Update AnnexOne Desktop: this copy sent no install ID")
		return
	}
	ctx := c.Request.Context()
	login := strings.ToLower(strings.TrimSpace(in.Login))
	fails := failKey(c.ClientIP(), login)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong passwords. Try again in 15 minutes, or reset your password.")
		return
	}
	u, company, targetCompanyID, err := a.findLoginTarget(ctx, login)
	if err != nil {
		_ = bcrypt.CompareHashAndPassword([]byte(dummyHash), []byte(in.Password))
		a.countFail(ctx, fails)
		fail(c, 401, "Email, username or password is incorrect")
		return
	}
	company, _, matched := a.authenticateLogin(ctx, u, company, targetCompanyID, in.Password, u.Role == "owner")
	if !matched {
		a.countFail(ctx, fails)
		fail(c, 401, "Email, username or password is incorrect")
		return
	}
	_ = a.redis.Del(ctx, fails).Err()
	switch {
	case !slices.Contains(printerRoles, u.Role):
		fail(c, 403, "Only the owner, an admin or a manager can sign in AnnexOne Desktop")
		return
	case u.DeleteAt != nil || company.DeleteAt != nil:
		fail(c, 423, "This account is locked while it is being deleted. Sign in on the web to keep it.")
		return
	}
	if mode, _ := deviceMode(company); company.Private && mode != "any" {
		fail(c, 403, company.Name+" opens only on the devices selected for it under Settings → Companies")
		return
	}
	// The plan (plans.go) must open AnnexOne Desktop; entitled checks it again on every call after this.
	access, err := a.accessFor(ctx, company.ID)
	if err != nil {
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	if access.Free || strings.EqualFold(access.Plan, "free") {
		fail(c, 402, "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan.")
		return
	}
	if !access.has("printing") {
		fail(c, 402, "Your plan does not include AnnexOne Desktop, or the account is suspended. Ask AnnexOne to change your plan.")
		return
	}
	token, now := printerTokenPrefix+randomToken(), time.Now().UTC()
	name := cmpOr(shortText(in.Name, 60), shortText(in.Hostname, 60), "Printing computer")
	c.Set("session", Session{UserID: u.ID, TenantID: company.ID})
	c.Set("user", u)
	devices := a.db.Collection("printing_devices")
	var dev PrintingDevice
	err = devices.FindOneAndUpdate(ctx, bson.M{"tid": company.ID, "cid": in.ClientID},
		bson.M{
			"$set": bson.M{"name": name, "hostname": shortText(in.Hostname, 80), "os": shortText(in.OS, 80), "ver": shortText(in.Version, 20),
				"ip": c.ClientIP(), "seen": now, "uid": u.ID, "in_at": now, "tok_h": printerTokenHash(token)},
			"$setOnInsert": bson.M{"_id": uuid.NewString(), "c_at": now},
		},
		options.FindOneAndUpdate().SetUpsert(true).SetReturnDocument(options.After)).Decode(&dev)
	if err != nil {
		dbError(c, err)
		return
	}
	// The company's first printing computer is its default one.
	if n, e := devices.CountDocuments(ctx, bson.M{"tid": company.ID, "is_def": true}); e == nil && n == 0 {
		if _, e = devices.UpdateOne(ctx, bson.M{"_id": dev.ID}, bson.M{"$set": bson.M{"is_def": true}}); e == nil {
			dev.IsDefault = true
		}
	}
	if err = a.auditChange(ctx, c, "connected printer", "printing_devices", dev.ID, u.Name+" signed in AnnexOne Desktop on "+dev.Name, nil,
		map[string]any{"name": dev.Name, "hostname": dev.Hostname, "version": dev.Version}); err != nil {
		_, _ = devices.UpdateOne(ctx, bson.M{"_id": dev.ID}, bson.M{"$unset": bson.M{"tok_h": ""}})
		dbError(c, err)
		return
	}
	a.changed(company.ID, "printing", "")
	dev.UserName, dev.Connected = u.Name, true
	companiesRows, _ := a.firmCompanies(ctx, u)
	var allCompanies []gin.H
	for _, comp := range companiesRows {
		allCompanies = append(allCompanies, printerCompany(comp))
	}
	if len(allCompanies) == 0 {
		allCompanies = []gin.H{printerCompany(company)}
	}
	ok(c, 200, "Signed in as "+u.Name+" · "+company.Name, gin.H{"token": token, "device": dev, "user": printerUser(u), "company": printerCompany(company), "companies": allCompanies, "plan": desktopPlan(access)})
}

// printerAuth admits a request with a printer token (Authorization: Bearer apt_…) whose computer is signed in and
// whose person still may use it.
func (a *App) printerAuth(c *gin.Context) {
	auth := c.GetHeader("Authorization")
	token := ""
	if len(auth) > 7 && strings.EqualFold(auth[:7], "bearer ") {
		token = strings.TrimSpace(auth[7:])
	}
	if !strings.HasPrefix(token, printerTokenPrefix) || len(token) != len(printerTokenPrefix)+64 {
		fail(c, 401, "Sign in to AnnexOne Desktop")
		return
	}
	ctx := c.Request.Context()
	devices := a.db.Collection("printing_devices")
	var dev PrintingDevice
	if err := devices.FindOne(ctx, bson.M{"tok_h": printerTokenHash(token)}).Decode(&dev); err != nil {
		fail(c, 401, "This computer was signed out of AnnexOne Desktop. Sign in again.")
		return
	}
	u, err := a.activeUser(ctx, dev.UserID, dev.TenantID)
	if err != nil || !slices.Contains(printerRoles, u.Role) {
		_, _ = devices.UpdateOne(ctx, bson.M{"_id": dev.ID}, bson.M{"$unset": bson.M{"tok_h": ""}})
		fail(c, 401, "The account that signed in this computer can no longer print for the company. Sign in again.")
		return
	}
	if time.Since(dev.LastSeen) > time.Minute {
		dev.LastSeen, dev.IP = time.Now().UTC(), c.ClientIP()
		_, _ = devices.UpdateOne(ctx, bson.M{"_id": dev.ID}, bson.M{"$set": bson.M{"seen": dev.LastSeen, "ip": dev.IP}})
	}
	c.Set("session", Session{UserID: u.ID, TenantID: dev.TenantID})
	c.Set("user", u)
	c.Set("printer", dev)
	c.Next()
}

func printerOf(c *gin.Context) PrintingDevice { return c.MustGet("printer").(PrintingDevice) }

// endPrinters signs out every computer a person signed in to AnnexOne Desktop, when all their sessions end (a
// password reset, leaving the team, deleting the account).
func (a *App) endPrinters(ctx context.Context, userID string) error {
	var list []PrintingDevice
	cur, err := a.db.Collection("printing_devices").Find(ctx, bson.M{"uid": userID, "tok_h": bson.M{"$gt": ""}}, options.Find().SetProjection(bson.M{"tid": 1}))
	if err == nil {
		err = cur.All(ctx, &list)
	}
	if err != nil || len(list) == 0 {
		return err
	}
	if _, err = a.db.Collection("printing_devices").UpdateMany(ctx, bson.M{"uid": userID}, bson.M{"$unset": bson.M{"tok_h": ""}}); err != nil {
		return err
	}
	for _, d := range list {
		_, _ = a.toPrinter(ctx, d.TenantID, d.ID, "revoked", gin.H{"message": "The account that signed in this computer was signed out everywhere."})
		_ = a.redis.Del(ctx, a.printDeviceKey(d.TenantID, d.ID)).Err()
		a.changed(d.TenantID, "printing", "")
	}
	return nil
}

// printerPrintSettings: GET /printer/print-settings, the company's print settings (the web app's Settings → Printing:
// page size and orientation, copies, colour, details, terms), which every PDF it sends follows; canEdit says if this
// sign-in may change them. The bank account and UPI ID are business details, changed in the web app only.
func (a *App) printerPrintSettings(c *gin.Context) {
	var company Company
	if err := a.readCompany(c.Request.Context(), tenant(c), &company); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Print settings", gin.H{"print": company.Print, "canEdit": canWrite(actor(c).Role, "team")})
}

// printerSavePrintSettings: PUT /printer/print-settings saves them as the web app does (updatePrint), and open pages
// of the company reload them.
func (a *App) printerSavePrintSettings(c *gin.Context) {
	a.updatePrint(c)
	if c.Writer.Status() < 300 {
		a.changed(tenant(c), "company", "")
	}
}

// printerMe: GET /printer/me, the computer, who signed it in and the company it prints for.
func (a *App) printerMe(c *gin.Context) {
	ctx, list := c.Request.Context(), []PrintingDevice{printerOf(c)}
	var company Company
	if err := a.readCompany(ctx, list[0].TenantID, &company); err != nil {
		dbError(c, err)
		return
	}
	a.withPrinterState(ctx, list)
	u := actor(c)
	companiesRows, _ := a.firmCompanies(ctx, u)
	var allCompanies []gin.H
	for _, comp := range companiesRows {
		allCompanies = append(allCompanies, printerCompany(comp))
	}
	if len(allCompanies) == 0 {
		allCompanies = []gin.H{printerCompany(company)}
	}
	// plan: what the account's plan opens of the app (desktopPlan), for it to show those parts and lock the rest.
	access, err := a.accessOf(c)
	if err != nil {
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	ok(c, 200, "Signed in as "+u.Name+" · "+company.Name, gin.H{"device": list[0], "user": printerUser(u), "company": printerCompany(company), "companies": allCompanies, "plan": desktopPlan(access)})
}

// printerSwitchCompany: POST /api/desktop/switch-company {companyId, mpin} switches printer to another of the user's companies using M-PIN.
func (a *App) printerSwitchCompany(c *gin.Context) {
	var in struct {
		CompanyID string `json:"companyId"`
		MPin      string `json:"mpin"`
	}
	if c.ShouldBindJSON(&in) != nil || in.CompanyID == "" {
		fail(c, 400, "Select a company and enter its M-PIN")
		return
	}
	u, dev, ctx := actor(c), printerOf(c), c.Request.Context()
	if !slices.Contains(firmIDs(u), in.CompanyID) {
		fail(c, 404, "This company is not on your account")
		return
	}
	var targetCompany Company
	if err := a.readCompany(ctx, in.CompanyID, &targetCompany); err != nil {
		dbError(c, err)
		return
	}
	if targetCompany.DeleteAt != nil {
		fail(c, 423, "This company is locked while it is being deleted")
		return
	}
	if targetCompany.Private {
		fail(c, 423, targetCompany.Name+" is private: sign in to it directly with its own password")
		return
	}
	targetAccess, err := a.accessFor(ctx, targetCompany.ID)
	if err != nil {
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	if targetAccess.Free || strings.EqualFold(targetAccess.Plan, "free") || !targetAccess.has("printing") {
		fail(c, 402, "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan.")
		return
	}

	fails := failKey(c.ClientIP(), "pswitch:"+u.ID)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong M-PIN or password attempts. Try again in 15 minutes.")
		return
	}
	// Verify a live, non-aged M-Pin for this user+company OR that company's own password.
	matched := false
	var matchedPinID string
	var livePins []MPin
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"uid": u.ID, "tid": in.CompanyID})
	if err == nil {
		var pins []MPin
		if err = cur.All(ctx, &pins); err == nil {
			for _, p := range pins {
				if !a.pinLive(p) {
					continue
				}
				livePins = append(livePins, p)
				if subtle.ConstantTimeCompare(a.pinHash(p.Device, p.TenantID, in.MPin, p.Salt), p.Hash) == 1 {
					matched = true
					matchedPinID = p.ID
					break
				}
			}
		}
	}
	if !matched {
		if targetCompany.ID == u.TenantID {
			matched = accountPassword(a.withHash(ctx, u), in.MPin)
		} else if targetCompany.FirmPassword != "" {
			matched = len(in.MPin) <= 72 && bcrypt.CompareHashAndPassword([]byte(targetCompany.FirmPassword), []byte(in.MPin)) == nil
		} else {
			// Legacy firm added before mandatory firm passwords
			matched = accountPassword(a.withHash(ctx, u), in.MPin)
		}
	}
	if !matched {
		if pinPattern.MatchString(in.MPin) && len(livePins) > 0 {
			for _, p := range livePins {
				var updated MPin
				if e := a.db.Collection("mpins").FindOneAndUpdate(ctx, bson.M{"_id": p.ID, "ref": p.Ref}, bson.M{"$inc": bson.M{"fails": 1}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&updated); e == nil && updated.Fails >= maxPinTries {
					a.dropPin(c, updated, fmt.Sprintf("The M-Pin on %s was removed after %d wrong tries", deviceName(updated.Agent), maxPinTries))
				}
			}
		}
		a.countFail(ctx, fails)
		fail(c, 422, "Incorrect M-PIN or password for "+targetCompany.Name)
		return
	}
	if matchedPinID != "" {
		_, _ = a.db.Collection("mpins").UpdateOne(ctx, bson.M{"_id": matchedPinID}, bson.M{"$set": bson.M{"fails": 0, "used": time.Now().UTC()}})
	}
	_ = a.redis.Del(ctx, fails).Err()

	cid := cmp.Or(dev.ClientID, dev.ID)
	token, now := printerTokenPrefix+randomToken(), time.Now().UTC()
	devices := a.db.Collection("printing_devices")
	var newDev PrintingDevice
	err = devices.FindOneAndUpdate(ctx, bson.M{"tid": targetCompany.ID, "cid": cid},
		bson.M{
			"$set": bson.M{
				"name": dev.Name, "hostname": dev.Hostname, "os": dev.OS, "ver": dev.Version,
				"ip": c.ClientIP(), "seen": now, "uid": u.ID, "in_at": now, "tok_h": printerTokenHash(token),
				"ports": dev.Ports,
			},
			"$setOnInsert": bson.M{"_id": uuid.NewString(), "c_at": now},
		},
		options.FindOneAndUpdate().SetUpsert(true).SetReturnDocument(options.After)).Decode(&newDev)
	if err != nil {
		dbError(c, err)
		return
	}
	if n, e := devices.CountDocuments(ctx, bson.M{"tid": targetCompany.ID, "is_def": true}); e == nil && n == 0 {
		if _, e = devices.UpdateOne(ctx, bson.M{"_id": newDev.ID}, bson.M{"$set": bson.M{"is_def": true}}); e == nil {
			newDev.IsDefault = true
		}
	}

	// Unset old device token so previous connection retires
	if dev.TenantID != targetCompany.ID {
		_, _ = devices.UpdateOne(ctx, bson.M{"_id": dev.ID}, bson.M{"$unset": bson.M{"tok_h": ""}})
		_, _ = a.toPrinter(ctx, dev.TenantID, dev.ID, "revoked", gin.H{"message": "Switched to " + targetCompany.Name})
		_ = a.redis.Del(ctx, a.printDeviceKey(dev.TenantID, dev.ID)).Err()
		a.changed(dev.TenantID, "printing", "")
	}

	a.changed(targetCompany.ID, "printing", "")
	newDev.UserName, newDev.Connected = u.Name, true

	companiesRows, _ := a.firmCompanies(ctx, u)
	var allCompanies []gin.H
	for _, comp := range companiesRows {
		allCompanies = append(allCompanies, printerCompany(comp))
	}
	if len(allCompanies) == 0 {
		allCompanies = []gin.H{printerCompany(targetCompany)}
	}

	ok(c, 200, "Switched to "+targetCompany.Name, gin.H{
		"token":     token,
		"device":    newDev,
		"user":      printerUser(u),
		"company":   printerCompany(targetCompany),
		"companies": allCompanies,
		"plan":      desktopPlan(targetAccess),
	})
}

// printerLogout: POST /printer/logout signs the app out; its token stops working at once.
func (a *App) printerLogout(c *gin.Context) {
	dev, ctx := printerOf(c), c.Request.Context()
	if _, err := a.db.Collection("printing_devices").UpdateOne(ctx, bson.M{"_id": dev.ID}, bson.M{"$unset": bson.M{"tok_h": ""}}); err != nil {
		dbError(c, err)
		return
	}
	_, _ = a.toPrinter(ctx, dev.TenantID, dev.ID, "revoked", gin.H{"message": "Signed out"})
	_ = a.redis.Del(ctx, a.printDeviceKey(dev.TenantID, dev.ID)).Err()
	if err := a.auditChange(ctx, c, "disconnected printer", "printing_devices", dev.ID, actor(c).Name+" signed out AnnexOne Desktop on "+dev.Name, nil, nil); err != nil {
		log.Printf("printing: audit of signing out %s failed: %v", dev.ID, err)
	}
	a.changed(dev.TenantID, "printing", "")
	ok(c, 200, "Signed out", nil)
}

var printerKinds = []string{"label", "receipt", "document", "virtual"}

// printerBeatTTL is how long a heartbeat sent every `every` seconds keeps the computer online.
func printerBeatTTL(every int) time.Duration {
	if every <= 0 {
		every = printerBeatDefault
	}
	every = min(max(every, printerBeatMin), printerBeatMax)
	return time.Duration(every) * time.Second * 5 / 2
}

// printerHeartbeat: POST /printer/heartbeat {name, version, printers, defaultPrinter, every} keeps the computer
// online (see printerBeatDefault) and its details and printers current; the app sends it every `every` seconds and
// whenever its printers change. Only a change is written and announced, so a beat costs one Redis call.
func (a *App) printerHeartbeat(c *gin.Context) {
	var in struct {
		Name           string         `json:"name"`
		Version        string         `json:"version"`
		Printers       *[]PrinterInfo `json:"printers"`
		DefaultPrinter string         `json:"defaultPrinter"`
		Every          int            `json:"every"`
	}
	if err := c.ShouldBindJSON(&in); err != nil && c.Request.ContentLength > 0 {
		badBody(c, "Invalid heartbeat", err)
		return
	}
	dev, ctx := printerOf(c), c.Request.Context()
	// Back after its beats lapsed (and its stream is open): the pages that showed it offline hear of it.
	_, beatErr := a.redis.SetArgs(ctx, a.printBeatKey(dev.TenantID, dev.ID), "1", redis.SetArgs{TTL: printerBeatTTL(in.Every), Get: true}).Result()
	back := errors.Is(beatErr, redis.Nil)
	set := bson.M{}
	changed := false
	if in.Printers != nil {
		list := *in.Printers
		if len(list) > 64 {
			list = list[:64]
		}
		for i := range list {
			list[i].Name, list[i].Status = shortText(list[i].Name, 200), shortText(list[i].Status, 40)
			if !slices.Contains(printerKinds, list[i].Kind) {
				list[i].Kind = "document"
			}
		}
		list = slices.DeleteFunc(list, func(p PrinterInfo) bool { return p.Name == "" })
		if !slices.Equal(list, dev.Printers) {
			set["printers"], changed = list, true
		}
	}
	if p := shortText(in.DefaultPrinter, 200); p != "" && p != dev.DefaultPrinter {
		set["def_printer"], changed = p, true
	}
	if name := shortText(in.Name, 60); name != "" && name != dev.Name {
		set["name"], changed = name, true
	}
	if v := shortText(in.Version, 20); v != "" && v != dev.Version {
		set["ver"], changed = v, true
	}
	if len(set) > 0 {
		set["seen"], set["ip"] = time.Now().UTC(), c.ClientIP()
		if _, err := a.db.Collection("printing_devices").UpdateOne(ctx, bson.M{"_id": dev.ID}, bson.M{"$set": set}); err != nil {
			dbError(c, err)
			return
		}
	}
	if changed || back {
		a.changed(dev.TenantID, "printing", "")
	}
	ok(c, 200, "Up to date", nil)
}

// printerEvents: GET /printer/events, the computer's stream of server-sent events while the app runs:
//   - job: a print job (PrintJob); the jobs that waited while it was offline come first, oldest first.
//   - layouts: a layout was made, changed or deleted ({id}); the app reloads its list.
//   - revoked: the computer was signed out or removed ({message}); the stream ends.
//
// The computer counts as online while it is open.
func (a *App) printerEvents(c *gin.Context) {
	dev := printerOf(c)
	tid, ctx, who := dev.TenantID, c.Request.Context(), "printer:"+dev.ID
	if !a.openStream(who) {
		fail(c, 429, "This computer has too many streams open")
		return
	}
	defer a.closeStream(who)
	own, leaveOwn, err := a.live.join(ctx, a.printChannel(tid, dev.ID))
	if err != nil {
		fail(c, 503, "Live printing is unavailable; the app tries again")
		return
	}
	defer leaveOwn()
	all, leaveAll, err := a.live.join(ctx, a.printBroadcastChannel(tid))
	if err != nil {
		fail(c, 503, "Live printing is unavailable; the app tries again")
		return
	}
	defer leaveAll()
	conn, key, beat := randomToken()[:16], a.printDeviceKey(tid, dev.ID), a.printBeatKey(tid, dev.ID)
	_ = a.redis.Set(ctx, key, conn, printerOnlineTTL).Err()
	// Connecting is a sign of life too; the app's heartbeats keep it from here (it sends one as it connects).
	_ = a.redis.Set(ctx, beat, "1", printerBeatTTL(0)).Err()
	a.changed(tid, "printing", "")
	defer func() {
		done, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		_ = releaseScript.Run(done, a.redis, []string{key}, conn).Err()
		a.changed(tid, "printing", "")
	}()
	c.Header("Content-Type", "text/event-stream")
	c.Header("X-Accel-Buffering", "no")
	c.Status(http.StatusOK)
	send := func(event string, data []byte) {
		if len(data) == 0 || string(data) == "null" {
			data = []byte("{}")
		}
		_, _ = fmt.Fprintf(c.Writer, "event: %s\ndata: %s\n\n", event, data)
	}
	_, _ = c.Writer.WriteString(": connected\nretry: 5000\n\n")
	var waiting []PrintJob
	jobs := a.db.Collection("printing_jobs")
	pending := bson.M{"tid": tid, "dev": dev.ID, "status": bson.M{"$in": bson.A{"queued", "sent"}}, "c_at": bson.M{"$gte": time.Now().Add(-printerPending)}}
	if cur, e := jobs.Find(ctx, pending, options.Find().SetSort(bson.D{{Key: "c_at", Value: 1}}).SetLimit(100)); e == nil {
		_ = cur.All(ctx, &waiting)
	}
	for i := range waiting {
		waiting[i].unpack()
		if data, e := json.Marshal(waiting[i]); e == nil {
			send("job", data)
		}
	}
	if len(waiting) > 0 {
		_, _ = jobs.UpdateMany(ctx, merge(pending, bson.M{"status": "queued"}), bson.M{"$set": bson.M{"status": "sent", "u_at": time.Now().UTC()}})
	}
	c.Writer.Flush()
	ping := time.NewTicker(printerPing)
	defer ping.Stop()
	for {
		var payload string
		select {
		case <-ctx.Done():
			return
		case payload = <-own:
		case payload = <-all:
		case <-ping.C:
			// No heartbeat for 2.5 beats: the computer is gone though its stream is not. End the stream, so it shows
			// offline now; a computer that is still there opens a new one in seconds.
			if n, e := a.redis.Exists(context.Background(), beat).Result(); e == nil && n == 0 {
				log.Printf("printing: %s (%s) sent no heartbeat; closing its stream", dev.Name, dev.ID)
				return
			}
			_ = a.redis.Set(context.Background(), key, conn, printerOnlineTTL).Err()
			_, _ = c.Writer.WriteString(": ping\n\n")
			c.Writer.Flush()
			continue
		}
		var ev struct {
			E string          `json:"e"`
			D json.RawMessage `json:"d"`
		}
		if json.Unmarshal([]byte(payload), &ev) != nil || ev.E == "" {
			continue
		}
		send(ev.E, ev.D)
		c.Writer.Flush()
		if ev.E == "revoked" {
			return
		}
	}
}

// printerJobFile: GET /printer/jobs/:id/file, the PDF or picture sent with one of this computer's jobs (job.file).
func (a *App) printerJobFile(c *gin.Context) {
	dev, ctx := printerOf(c), c.Request.Context()
	var f printFileDoc
	if err := a.files.Collection("printing_files").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": dev.TenantID, "dev": dev.ID}).Decode(&f); err != nil {
		if errors.Is(err, mongo.ErrNoDocuments) {
			fail(c, 404, "This job's file is gone (files are kept for two days); send the job again")
			return
		}
		dbError(c, err)
		return
	}
	c.Header("Cache-Control", "no-store")
	c.Data(200, f.Type, f.Data)
}

var jobStatuses = []string{"received", "printing", "printed", "failed", "cancelled"}

// printerJobStatus: POST /printer/jobs/:id/status {status, error, printer} is what became of a job on this computer.
func (a *App) printerJobStatus(c *gin.Context) {
	var in struct {
		Status  string `json:"status"`
		Error   string `json:"error"`
		Printer string `json:"printer"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || !slices.Contains(jobStatuses, in.Status) {
		fail(c, 400, "Status must be one of "+strings.Join(jobStatuses, ", "))
		return
	}
	dev, ctx := printerOf(c), c.Request.Context()
	update := bson.M{"$set": bson.M{"status": in.Status, "u_at": time.Now().UTC()}}
	if e := shortText(in.Error, 300); e != "" {
		update["$set"].(bson.M)["err"] = e
	} else {
		update["$unset"] = bson.M{"err": ""}
	}
	if p := shortText(in.Printer, 200); p != "" {
		update["$set"].(bson.M)["printer"] = p
	}
	res, err := a.db.Collection("printing_jobs").UpdateOne(ctx, bson.M{"_id": c.Param("id"), "tid": dev.TenantID, "dev": dev.ID}, update)
	if err != nil {
		dbError(c, err)
		return
	}
	if res.MatchedCount == 0 {
		fail(c, 404, "This computer has no such job")
		return
	}
	a.changed(dev.TenantID, "printing", "")
	ok(c, 200, "Job "+in.Status, nil)
}
