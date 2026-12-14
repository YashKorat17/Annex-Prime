package app

import (
	"cmp"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Devices are the browsers signed in to an account: each sign-in is a session in Redis, and each browser
// keeps a random device cookie for 400 days, so it is the same device after signing out and in. People see
// their own devices and sign them out. Once they choose a main device, with a code sent to their email, only
// that device signs out the others (and changes the password), so someone who learned the password cannot
// throw the owner out. Email stays the way back in: a code makes another device main.

const deviceCookie = "annexprime_device"

// deviceID is the hash of this browser's device cookie, as sessions and the account store it. A browser
// without one gets one now, the same one however often a call asks (saving an M-Pin while signing in does twice).
func (a *App) deviceID(c *gin.Context) string {
	if id := c.GetString("deviceID"); id != "" {
		return id
	}
	token, err := c.Cookie(deviceCookie)
	if err != nil || len(token) != 64 {
		token = randomToken()
		c.SetSameSite(http.SameSiteStrictMode)
		c.SetCookie(deviceCookie, token, 400*24*60*60, "/api", "", a.cfg.SecureCookies, true)
	}
	sum := sha256.Sum256([]byte(token))
	id := hex.EncodeToString(sum[:])
	c.Set("deviceID", id)
	return id
}

// deviceOf reads this browser's device ID without giving it one: blank for a browser that has none.
func deviceOf(c *gin.Context) string {
	token, err := c.Cookie(deviceCookie)
	if err != nil || len(token) != 64 {
		return ""
	}
	sum := sha256.Sum256([]byte(token))
	return hex.EncodeToString(sum[:])
}

// deviceName reads a user agent as "Chrome on Windows": enough to tell your own devices apart. AnnexOne Desktop's window
// is Edge's WebView2, so its agent names Edge too: the app adds its own name to it (AnnexOneDesktop/<version>, its lib.rs),
// and its own calls to the server send AnnexOne-Desktop/<version> (cloud.rs), so both are read before any browser.
func deviceName(agent string) string {
	browser, system := "Browser", "an unknown system"
	for _, b := range [][2]string{{"AnnexOneDesktop/", "AnnexOne Desktop"}, {"AnnexOne-Desktop/", "AnnexOne Desktop"}, {"Edg/", "Edge"}, {"OPR/", "Opera"}, {"SamsungBrowser/", "Samsung Internet"}, {"Firefox/", "Firefox"}, {"FxiOS/", "Firefox"}, {"CriOS/", "Chrome"}, {"Chrome/", "Chrome"}, {"Safari/", "Safari"}} {
		if strings.Contains(agent, b[0]) {
			browser = b[1]
			break
		}
	}
	// Android names Linux, and iPhones and iPads name Mac OS X, so they come first.
	for _, s := range [][2]string{{"Android", "Android"}, {"iPhone", "iPhone"}, {"iPad", "iPad"}, {"Windows", "Windows"}, {"CrOS", "ChromeOS"}, {"Mac OS X", "Mac"}, {"Linux", "Linux"}} {
		if strings.Contains(agent, s[0]) {
			system = s[1]
			break
		}
	}
	return browser + " on " + system
}

type Device struct {
	ID      string    `json:"id"`
	Name    string    `json:"name"`
	IP      string    `json:"ip"`
	At      time.Time `json:"signedInAt"`
	Seen    time.Time `json:"lastSeen"`
	Current bool      `json:"current"`
	Main    bool      `json:"main"`
	// Pins: the M-Pins saved on this device, one a company, to remove them; none for none. A device signed out
	// that keeps an M-Pin is listed too (SignedOut), since the M-Pin still signs it in.
	Pins      []DevicePin `json:"pins,omitempty"`
	SignedOut bool        `json:"signedOut,omitempty"`
}

// DevicePin is one M-Pin a device keeps: its ID (to remove it), the company it opens, when it was saved and used.
type DevicePin struct {
	ID        string    `json:"id"`
	Company   string    `json:"company"`
	CompanyID string    `json:"companyId"`
	At        time.Time `json:"savedAt"`
	Used      time.Time `json:"usedAt"`
	Expires   time.Time `json:"expiresAt"` // 60 days after it was saved, or sooner when it goes unused (mpin.go)
}

// PinPlace is one company of the account and the M-Pin this device keeps for it, if any (Settings → Devices).
type PinPlace struct {
	ID   string     `json:"id"`
	Name string     `json:"name"`
	Main bool       `json:"main"`
	Pin  *DevicePin `json:"pin,omitempty"`
}

// sessionsOf reads a person's live sessions by their Redis key; ended ones leave the person's list.
func (a *App) sessionsOf(ctx context.Context, userID string) (map[string]Session, error) {
	keys, err := a.redis.SMembers(ctx, userSessionsKey(userID)).Result()
	if err != nil || len(keys) == 0 {
		return map[string]Session{}, err
	}
	values, err := a.redis.MGet(ctx, keys...).Result()
	if err != nil {
		return nil, err
	}
	live, ended := map[string]Session{}, []string{}
	for i, v := range values {
		var s Session
		if raw, isText := v.(string); isText && json.Unmarshal([]byte(raw), &s) == nil {
			live[keys[i]] = s
		} else {
			ended = append(ended, keys[i])
		}
	}
	if len(ended) > 0 {
		_ = a.redis.SRem(ctx, userSessionsKey(userID), ended).Err()
	}
	return live, nil
}

// listDevices lists the signed-in person's devices, latest used first, and whether this one is main.
func (a *App) listDevices(c *gin.Context) {
	u, mine := actor(c), c.GetString("sessionKey")
	sessions, err := a.sessionsOf(c.Request.Context(), u.ID)
	if err != nil {
		fail(c, 503, "Devices are unavailable; try again")
		return
	}
	pins, err := a.pinsOf(c.Request.Context(), u.ID)
	if err != nil {
		dbError(c, err)
		return
	}
	// Each company's M-Pin is named by its company.
	names := map[string]string{}
	companies, err := a.firmCompanies(c.Request.Context(), u)
	if err != nil {
		dbError(c, err)
		return
	}
	for _, f := range companies {
		names[f.ID] = f.Name
	}
	pinOf := func(p MPin) DevicePin {
		return DevicePin{ID: p.Ref, Company: cmp.Or(names[p.TenantID], "A removed company"), CompanyID: p.TenantID, At: p.At, Used: p.Used, Expires: p.expiresAt()}
	}
	listOf := func(device string) []DevicePin {
		out := []DevicePin{}
		for _, p := range pins[device] {
			out = append(out, pinOf(p))
		}
		return out
	}
	s := c.MustGet("session").(Session)
	this := s.Device
	devices, listed := []Device{}, map[string]bool{}
	for key, s := range sessions {
		listed[s.Device] = true
		devices = append(devices, Device{ID: strings.TrimPrefix(key, "annexprime:session:"), Name: deviceName(s.Agent), IP: s.IP, At: s.At, Seen: s.Seen, Current: key == mine, Main: u.MainDevice != "" && s.Device == u.MainDevice, Pins: listOf(s.Device)})
	}
	for device, list := range pins {
		if !listed[device] && len(list) > 0 {
			p := list[len(list)-1]
			seen := p.Used
			for _, x := range list {
				if x.Used.After(seen) {
					seen = x.Used
				}
			}
			if seen.IsZero() {
				seen = p.At
			}
			devices = append(devices, Device{Name: deviceName(p.Agent), IP: p.IP, At: p.At, Seen: seen, Main: device == u.MainDevice, Pins: listOf(device), SignedOut: true})
		}
	}
	slices.SortFunc(devices, func(x, y Device) int { return y.Seen.Compare(x.Seen) })
	// companies: every company of the account, with the M-Pin this device keeps for it.
	places := []PinPlace{}
	for _, f := range companies {
		// A private company has no M-Pin, so it is not offered (privacy.go).
		if f.Private {
			continue
		}
		place := PinPlace{ID: f.ID, Name: f.Name, Main: f.ID == u.TenantID}
		if i := slices.IndexFunc(pins[this], func(p MPin) bool { return p.TenantID == f.ID }); this != "" && i >= 0 {
			pin := pinOf(pins[this][i])
			place.Pin = &pin
		}
		places = append(places, place)
	}
	ok(c, 200, "Signed-in devices", gin.H{"devices": devices, "mainSet": u.MainDevice != "", "thisIsMain": u.MainDevice != "" && this == u.MainDevice, "email": u.Email, "canPin": this != "" && deviceOf(c) == this, "companies": places})
}

// removeDevice signs one device out. Any device signs itself out; others only from the main device, once
// there is one.
func (a *App) removeDevice(c *gin.Context) {
	u, s, mine := actor(c), c.MustGet("session").(Session), c.GetString("sessionKey")
	key := "annexprime:session:" + c.Param("id")
	sessions, err := a.sessionsOf(c.Request.Context(), u.ID)
	if err != nil {
		fail(c, 503, "Devices are unavailable; try again")
		return
	}
	target, found := sessions[key]
	switch {
	case !found:
		fail(c, 404, "This device is already signed out")
		return
	case key != mine && u.MainDevice != "" && s.Device != u.MainDevice:
		fail(c, 403, "Only your main device can sign out your other devices")
		return
	}
	if err = a.redis.Del(c.Request.Context(), key).Err(); err != nil {
		fail(c, 503, "The device could not be signed out; try again")
		return
	}
	a.hotSessions.forget(key)
	_ = a.redis.SRem(c.Request.Context(), userSessionsKey(u.ID), key).Err()
	// Signed out from another device, it loses its M-Pin too, or the M-Pin would sign it straight back in.
	// Signing itself out keeps it.
	if target.Device != "" && target.Device != s.Device {
		if _, err = a.db.Collection("mpins").DeleteMany(c.Request.Context(), bson.M{"dev": target.Device, "uid": u.ID}); err != nil {
			dbError(c, err)
			return
		}
	}
	name := deviceName(target.Agent)
	if err = a.auditChange(c.Request.Context(), c, "signed out device", "users", u.ID, u.Name+" signed out "+name, map[string]any{"device": name, "signedIn": true}, map[string]any{"device": name, "signedIn": false}); err != nil {
		dbError(c, err)
		return
	}
	if key == mine {
		c.SetSameSite(http.SameSiteStrictMode)
		c.SetCookie("annexprime_session", "", -1, "/api", "", a.cfg.SecureCookies, true)
	}
	ok(c, 200, name+" signed out", nil)
}

// mainDeviceCode emails the signed-in person the code that makes this device their main one.
func (a *App) mainDeviceCode(c *gin.Context) {
	a.mailCode(c, "main", actor(c).Email)
}

// setMainDevice makes this device the account's main one once the emailed code checks out; any earlier
// main device stops being main.
func (a *App) setMainDevice(c *gin.Context) {
	var in struct {
		Code string `json:"code"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid code", err)
		return
	}
	u, s := actor(c), c.MustGet("session").(Session)
	if s.Device == "" {
		fail(c, 409, "Sign out and in again on this device first")
		return
	}
	if err := a.checkOTP(c.Request.Context(), "main", u.Email, in.Code); err != nil {
		operationError(c, err)
		return
	}
	name := deviceName(s.Agent)
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, "tid": u.TenantID}, bson.M{"$set": bson.M{"main_dev": s.Device}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "set main device", "users", u.ID, u.Name+" made "+name+" their main device", map[string]any{"mainDevice": u.MainDevice != ""}, map[string]any{"mainDevice": name})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.forgetUser(c.Request.Context(), u.ID)
	ok(c, 200, name+" is now your main device", nil)
}

// signOutAll signs the person out of every device at once: every browser and phone, every computer running AnnexOne
// Desktop with their sign-in, and the M-Pins of every other device, so none signs straight back in. {keepThis: true}
// keeps this device signed in. Once there is a main device, only it may do this, as with signing out one other device.
// The person hears of it by email (the devices.signed-out event, events.go).
func (a *App) signOutAll(c *gin.Context) {
	var in struct {
		KeepThis bool `json:"keepThis"`
	}
	if err := c.ShouldBindJSON(&in); err != nil && c.Request.ContentLength > 0 {
		badBody(c, "Invalid request", err)
		return
	}
	u, s, mine := actor(c), c.MustGet("session").(Session), c.GetString("sessionKey")
	if u.MainDevice != "" && s.Device != u.MainDevice {
		fail(c, 403, "Only your main device can sign out your other devices")
		return
	}
	ctx := c.Request.Context()
	sessions, err := a.sessionsOf(ctx, u.ID)
	if err != nil {
		fail(c, 503, "Devices are unavailable; try again")
		return
	}
	keep := ""
	if in.KeepThis {
		keep = mine
		// endSessions takes in AnnexOne Desktop only when it signs out everywhere; here this browser stays.
		if err = a.endPrinters(ctx, u.ID); err != nil {
			log.Printf("signing out the printers of %s failed: %v", u.ID, err)
		}
	}
	if err = a.endSessions(ctx, u.ID, keep); err != nil {
		fail(c, 503, "The devices could not be signed out; try again")
		return
	}
	// The M-Pins of every other device go too; this device's stay, as when it signs itself out.
	filter := bson.M{"uid": u.ID}
	if s.Device != "" {
		filter["dev"] = bson.M{"$ne": s.Device}
	}
	if _, err = a.db.Collection("mpins").DeleteMany(ctx, filter); err != nil {
		dbError(c, err)
		return
	}
	others := len(sessions)
	if _, here := sessions[mine]; here && in.KeepThis {
		others--
	}
	what := fmt.Sprintf("%s signed out %d device(s) at once", u.Name, others)
	if in.KeepThis {
		what += ", keeping " + deviceName(s.Agent)
	}
	if err = a.auditChange(ctx, c, "signed out all devices", "users", u.ID, what, map[string]any{"devices": len(sessions)}, map[string]any{"devices": len(sessions) - others, "keptThis": in.KeepThis}); err != nil {
		dbError(c, err)
		return
	}
	// The open pages of each of the account's companies hear of it and go to sign-in at once (liveEvents).
	companies, err := a.firmCompanies(ctx, u)
	if err != nil {
		log.Printf("sign out everywhere: the companies of %s: %v", u.ID, err)
	}
	for _, f := range companies {
		a.changed(f.ID, "devices", "")
	}
	a.emit(Event{Type: "devices.signed-out", UID: u.ID, TID: u.TenantID, Email: u.Email, Name: u.Name, Device: deviceName(s.Agent), IP: c.ClientIP(), Count: others, Kept: in.KeepThis})
	if !in.KeepThis {
		c.SetSameSite(http.SameSiteStrictMode)
		c.SetCookie("annexprime_session", "", -1, "/api", "", a.cfg.SecureCookies, true)
		ok(c, 200, "Signed out of every device", gin.H{"signedOut": others, "keptThis": false})
		return
	}
	ok(c, 200, fmt.Sprintf("Signed out of %d other device(s)", others), gin.H{"signedOut": others, "keptThis": true})
}

// tellSignedOut handles devices.signed-out: an email to the person, so a sign-out they did not do shows at once.
func (a *App) tellSignedOut(e Event) error {
	if e.Email == "" {
		return nil
	}
	where := "every device, this one included"
	if e.Kept {
		where = "every device except " + e.Device
	}
	body := fmt.Sprintf("Hello %s,\n\nYour AnnexOne account was just signed out of %s (%d device(s)), from %s at %s, on %s.\n"+
		"Computers running AnnexOne Desktop with your sign-in were signed out too, and the M-Pins of the other devices were removed.\n\n"+
		"If this was not you, reset your password now and make your own device the main one (Settings → Devices and safety).\n",
		e.Name, where, e.Count, e.Device, e.IP, e.At.In(istZone).Format("2 Jan 2006, 3:04 PM"))
	return a.mail(e.Email, "Your AnnexOne account was signed out everywhere", body)
}
