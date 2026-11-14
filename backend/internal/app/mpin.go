package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"regexp"
	"slices"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

// M-Pin: a saved device signs in with a short number instead of the password. A device's M-Pin belongs to one device,
// the browser holding the device cookie (devices.go), and works on that device alone: the server keeps it under the
// device's ID, which no other browser has. It stands for the account's password, so it signs in to the company the
// account registered (and every firm without an M-Pin yet); saving or changing it takes the account's password. A
// device keeps one M-Pin, of one account; saving another replaces it.
//
// A saved device's sign-in page lists every company of the account: the registered one takes the device's M-Pin, and
// each other firm takes its own M-Pin (firms.go), the one M-Pin that firm has on every device. Wrong firm M-Pins lock
// that firm for 15 minutes, as when switching to it; five wrong device M-Pins in a row remove the device's M-Pin, and
// so do signing that device out from another one, a password reset by email and a password change (on the other
// devices). Signing out on the device itself keeps it: that is when it is used.

const maxPinTries = 5

var pinPattern = regexp.MustCompile(`^[0-9]{4,6}$`)

type MPin struct {
	ID       string    `bson:"_id"` // pinKey: the device and the company
	Device   string    `bson:"dev"` // the hash of the device cookie, as sessions store it
	Ref      string    `bson:"ref"` // the ID the devices list shows, so the device's own ID never leaves the server
	UserID   string    `bson:"uid"`
	TenantID string    `bson:"tid"` // the company it opens: deleting the company removes its M-Pins
	Hash     string    `bson:"pin_h"`
	Length   int       `bson:"len"`
	Fails    int       `bson:"fails,omitempty"`
	Agent    string    `bson:"agent,omitempty"`
	IP       string    `bson:"ip,omitempty"`
	At       time.Time `bson:"c_at"`
	Used     time.Time `bson:"used,omitempty"`
}

// pinKey is the ID of the M-Pin a device keeps for one company.
func pinKey(device, tid string) string { return device + ":" + tid }

// movePins gives M-Pins saved before each company had its own their new ID, once at start-up: the device's own,
// for the account's registered company (the one they signed in to).
func (a *App) movePins(ctx context.Context) {
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"dev": bson.M{"$exists": false}})
	if err != nil {
		log.Printf("M-Pins: reading the old ones failed: %v", err)
		return
	}
	var old []bson.M
	if err = cur.All(ctx, &old); err != nil {
		log.Printf("M-Pins: reading the old ones failed: %v", err)
		return
	}
	for _, p := range old {
		device, _ := p["_id"].(string)
		tid, _ := p["tid"].(string)
		if device == "" || tid == "" {
			continue
		}
		moved := bson.M{}
		for k, v := range p {
			moved[k] = v
		}
		moved["_id"], moved["dev"] = pinKey(device, tid), device
		if _, err = a.db.Collection("mpins").InsertOne(ctx, moved); err != nil && !mongo.IsDuplicateKeyError(err) {
			log.Printf("M-Pins: moving one failed: %v", err)
			continue
		}
		_, _ = a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": device})
	}
}

// pinProblem says what is wrong with a new M-Pin: 4 to 6 digits, and not one anyone guesses first.
func pinProblem(pin string) string {
	if !pinPattern.MatchString(pin) {
		return "The M-Pin must be 4 to 6 digits"
	}
	same, up, down := true, true, true
	for i := 1; i < len(pin); i++ {
		d := int(pin[i]) - int(pin[i-1])
		same, up, down = same && d == 0, up && (d == 1 || d == -9), down && (d == -1 || d == 9)
	}
	if same || up || down {
		return "Choose an M-Pin that is not a run like 1111 or 1234"
	}
	return ""
}

// asUser lets the audit name a person on a call that has no session yet (signing in, the sign-in page).
func asUser(c *gin.Context, u User) {
	c.Set("session", Session{UserID: u.ID, TenantID: u.TenantID})
	c.Set("user", u)
}

// savePin keeps a new M-Pin for this device and person, for the company the account registered (home), in place of
// any the device had: a device keeps one, of one account.
func (a *App) savePin(ctx context.Context, c *gin.Context, u User, company Company, device, pin string) error {
	hash, err := bcrypt.GenerateFromPassword([]byte(pin), bcrypt.DefaultCost)
	if err != nil {
		return err
	}
	agent := c.Request.UserAgent()
	if len(agent) > 300 {
		agent = agent[:300]
	}
	p := MPin{ID: pinKey(device, company.ID), Device: device, Ref: uuid.NewString(), UserID: u.ID, TenantID: company.ID, Hash: string(hash), Length: len(pin), Agent: agent, IP: c.ClientIP(), At: time.Now().UTC()}
	return a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("mpins").DeleteMany(ctx, bson.M{"dev": device, "_id": bson.M{"$ne": p.ID}}); e != nil {
			return e
		}
		if _, e := a.db.Collection("mpins").ReplaceOne(ctx, bson.M{"_id": p.ID}, p, options.Replace().SetUpsert(true)); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "saved M-Pin", "users", u.ID, u.Name+" saved an M-Pin for "+company.Name+" on "+deviceName(agent), map[string]any{"mpin": false}, map[string]any{"mpin": true, "device": deviceName(agent), "companyId": company.ID})
	})
}

// dropPins removes M-Pins of a person (all of them, or all but those on the device keep) after their password changed.
func (a *App) dropPins(ctx context.Context, userID, keep string) error {
	filter := bson.M{"uid": userID}
	if keep != "" {
		filter["dev"] = bson.M{"$ne": keep}
	}
	_, err := a.db.Collection("mpins").DeleteMany(ctx, filter)
	return err
}

// pinsOf reads a person's M-Pins by device, each device's in the order they were saved.
func (a *App) pinsOf(ctx context.Context, userID string) (map[string][]MPin, error) {
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"uid": userID}, options.Find().SetProjection(bson.M{"pin_h": 0}).SetSort(bson.D{{Key: "c_at", Value: 1}}))
	if err != nil {
		return nil, err
	}
	var list []MPin
	if err = cur.All(ctx, &list); err != nil {
		return nil, err
	}
	out := map[string][]MPin{}
	for _, p := range list {
		out[p.Device] = append(out[p.Device], p)
	}
	return out, nil
}

// devicePins is how many digits each company's M-Pin on one device has, by company.
func (a *App) devicePins(ctx context.Context, userID, device string) map[string]int {
	out := map[string]int{}
	if device == "" {
		return out
	}
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"dev": device, "uid": userID}, options.Find().SetProjection(bson.M{"tid": 1, "len": 1}))
	if err != nil {
		return out
	}
	var list []MPin
	if cur.All(ctx, &list) == nil {
		for _, p := range list {
			out[p.TenantID] = p.Length
		}
	}
	return out
}

// PinCompany is one company the sign-in page of a saved device offers. Own: it takes the firm's own M-Pin (the same on
// every device); else this device's M-Pin. Length: that M-Pin's digits.
type PinCompany struct {
	ID     string `json:"id"`
	Name   string `json:"name"`
	Length int    `json:"length"`
	Own    bool   `json:"own"`
}

// devicePinsFor reads the M-Pin this device keeps, the person it is of, and every company of their account in order
// with how the sign-in page opens it: a firm locked with its own M-Pin by that, the registered company and any firm
// without an M-Pin yet by the device's. The company the account worked in last comes first in the list.
// mongo.ErrNoDocuments: the device keeps no M-Pin of an account that is still there.
func (a *App) devicePinsFor(ctx context.Context, device string) (User, MPin, []Company, []PinCompany, error) {
	var u User
	var p MPin
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"dev": device}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}))
	if err != nil {
		return u, p, nil, nil, err
	}
	var pins []MPin
	if err = cur.All(ctx, &pins); err != nil {
		return u, p, nil, nil, err
	}
	if len(pins) == 0 {
		return u, p, nil, nil, mongo.ErrNoDocuments
	}
	if err = a.db.Collection("users").FindOne(ctx, bson.M{"_id": pins[0].UserID}).Decode(&u); err != nil {
		return u, p, nil, nil, err
	}
	i := slices.IndexFunc(pins, func(x MPin) bool { return x.UserID == u.ID && x.TenantID == u.TenantID })
	if i < 0 {
		return u, p, nil, nil, mongo.ErrNoDocuments
	}
	p = pins[i]
	companies, err := a.firmCompanies(ctx, u)
	if err != nil {
		return u, p, nil, nil, err
	}
	list := make([]PinCompany, 0, len(companies))
	for _, f := range companies {
		if pinLock(u, f) {
			list = append(list, PinCompany{ID: f.ID, Name: f.Name, Length: f.PinLength, Own: true})
		} else {
			list = append(list, PinCompany{ID: f.ID, Name: f.Name, Length: p.Length})
		}
	}
	if i := slices.IndexFunc(list, func(x PinCompany) bool { return x.ID == u.LastFirm }); i > 0 {
		list = append([]PinCompany{list[i]}, slices.Delete(list, i, i+1)...)
	}
	return u, p, companies, list, nil
}

// pinStatus tells the sign-in page whether this device is saved with an M-Pin, whose, and every company of that
// account with the M-Pin that opens it (the one worked in last first), so it can ask for one.
func (a *App) pinStatus(c *gin.Context) {
	ctx, device := c.Request.Context(), deviceOf(c)
	if device == "" {
		ok(c, 200, "No M-Pin on this device", gin.H{"set": false})
		return
	}
	u, _, _, list, err := a.devicePinsFor(ctx, device)
	if err != nil || !u.Active || len(list) == 0 {
		ok(c, 200, "No M-Pin on this device", gin.H{"set": false})
		return
	}
	ok(c, 200, "This device has an M-Pin", gin.H{"set": true, "name": u.Name, "company": list[0].Name, "length": list[0].Length, "companies": list})
}

// takePinTry counts a try on the M-Pin under key before it is checked, so tries sent side by side cannot get past
// the limit. false: the answer is written (no such M-Pin, or it went after too many tries).
func (a *App) takePinTry(c *gin.Context, key string) (MPin, bool) {
	ctx := c.Request.Context()
	var p MPin
	err := a.db.Collection("mpins").FindOneAndUpdate(ctx, bson.M{"_id": key}, bson.M{"$inc": bson.M{"fails": 1}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&p)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "No M-Pin is saved on this device. Use the password.")
		return p, false
	} else if err != nil {
		dbError(c, err)
		return p, false
	}
	if p.Fails > maxPinTries {
		_, _ = a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": p.ID, "ref": p.Ref})
		fail(c, 410, "This M-Pin was removed after too many wrong tries. Use the password.")
		return p, false
	}
	return p, true
}

// pinMatches checks a counted try. The right M-Pin starts the count again; a wrong one answers wrong (401 on the
// sign-in page, 422 for a signed-in switch, which must not sign out) with the tries left, and the last removes it.
func (a *App) pinMatches(c *gin.Context, p MPin, u User, pin string, wrong int) bool {
	ctx := c.Request.Context()
	if bcrypt.CompareHashAndPassword([]byte(p.Hash), []byte(pin)) != nil {
		left := maxPinTries - p.Fails
		if left <= 0 {
			if _, signedIn := c.Get("session"); !signedIn {
				asUser(c, u)
			}
			_ = a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, "The M-Pin on "+deviceName(p.Agent)+" was removed after "+fmt.Sprint(maxPinTries)+" wrong tries", map[string]any{"mpin": true}, map[string]any{"mpin": false})
			_, _ = a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": p.ID, "ref": p.Ref})
			fail(c, 410, fmt.Sprintf("Wrong M-Pin %d times, so it is removed from this device. Use the password.", maxPinTries))
			return false
		}
		tries := "tries"
		if left == 1 {
			tries = "try"
		}
		fail(c, wrong, fmt.Sprintf("Wrong M-Pin. %d %s left before it is removed from this device.", left, tries))
		return false
	}
	if _, err := a.db.Collection("mpins").UpdateOne(ctx, bson.M{"_id": p.ID, "ref": p.Ref}, bson.M{"$set": bson.M{"fails": 0, "used": time.Now().UTC()}}); err != nil {
		dbError(c, err)
		return false
	}
	return true
}

// pinLogin signs in on a saved device to one company of its account (company; blank: the first the sign-in page
// offers) and starts there. A firm locked with its own M-Pin takes that M-Pin and opens alone (wrong ones lock the firm
// for 15 minutes, as when switching); the registered company and firms without an M-Pin take the device's M-Pin, which
// stands for the account's password and opens all of those.
func (a *App) pinLogin(c *gin.Context) {
	var in struct {
		Pin     string `json:"pin"`
		Company string `json:"company"`
		Keep    bool   `json:"keep"` // stop the deletion of an account in its lock-in, as at sign-in
	}
	if c.ShouldBindJSON(&in) != nil || !pinPattern.MatchString(in.Pin) {
		fail(c, 400, "Enter your M-Pin: 4 to 6 digits")
		return
	}
	ctx, device := c.Request.Context(), deviceOf(c)
	if device == "" {
		fail(c, 404, "No M-Pin is saved on this device. Sign in with your password.")
		return
	}
	u, home, companies, list, err := a.devicePinsFor(ctx, device)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "No M-Pin is saved on this device. Sign in with your password.")
		return
	} else if err != nil {
		dbError(c, err)
		return
	}
	if !u.Active {
		_, _ = a.db.Collection("mpins").DeleteMany(ctx, bson.M{"dev": device})
		fail(c, 410, "The account of this M-Pin is no longer active. Sign in with your password.")
		return
	}
	if in.Company == "" && len(list) > 0 {
		in.Company = list[0].ID
	}
	i := slices.IndexFunc(companies, func(f Company) bool { return f.ID == in.Company })
	if i < 0 {
		fail(c, 404, "This company is no longer on the account. Pick another one, or sign in with your password.")
		return
	}
	target, open := companies[i], []string{}
	if pinLock(u, target) {
		asUser(c, u) // the audit names who a firm locked after wrong M-Pins belongs to
		if !a.firmPinOpens(c, u, target, in.Pin, 401) {
			return
		}
		open = append(open, target.ID)
	} else {
		p, found := a.takePinTry(c, home.ID)
		if !found {
			return
		}
		if !a.pinMatches(c, p, u, in.Pin, 401) {
			return
		}
		open = accountOpens(u, companies)
	}
	var company Company
	if err = a.readCompany(ctx, target.ID, &company); err != nil {
		dbError(c, err)
		return
	}
	if !a.lockIn(c, &u, &company, in.Keep) {
		return
	}
	if old, e := c.Cookie("annexprime_session"); e == nil {
		_ = a.redis.Del(ctx, sessionKey(old)).Err()
	}
	a.newSession(c, u, company, open)
}

// forgetPin removes this device's M-Pin from the sign-in page, for whoever holds the device: it is no longer saved,
// so every company of the account signs in with the password again (firms keep their own M-Pins for switching).
func (a *App) forgetPin(c *gin.Context) {
	ctx, device := c.Request.Context(), deviceOf(c)
	if device == "" {
		ok(c, 200, "No M-Pin on this device", nil)
		return
	}
	filter := bson.M{"dev": device}
	cur, err := a.db.Collection("mpins").Find(ctx, filter, options.Find().SetProjection(bson.M{"pin_h": 0}))
	var pins []MPin
	if err != nil || cur.All(ctx, &pins) != nil || len(pins) == 0 {
		ok(c, 200, "No M-Pin on this device", nil)
		return
	}
	if _, err = a.db.Collection("mpins").DeleteMany(ctx, filter); err != nil {
		dbError(c, err)
		return
	}
	var u User
	if a.db.Collection("users").FindOne(ctx, bson.M{"_id": pins[0].UserID}).Decode(&u) == nil {
		asUser(c, u)
		_ = a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, u.Name+" removed "+fmt.Sprint(len(pins))+" M-Pin(s) on "+deviceName(pins[0].Agent)+" from the sign-in page", map[string]any{"mpin": true}, map[string]any{"mpin": false})
		a.changed(u.TenantID, "devices", "")
	}
	if len(pins) == 1 {
		ok(c, 200, "M-Pin removed from this device", nil)
		return
	}
	ok(c, 200, fmt.Sprintf("%d M-Pins removed from this device", len(pins)), nil)
}

// setPin saves or changes this device's M-Pin, for the company the account registered, from any company it works in,
// once the account's password checks out: the password is all it takes.
func (a *App) setPin(c *gin.Context) {
	var in struct {
		Pin      string `json:"pin"`
		Password string `json:"password"`
	}
	if c.ShouldBindJSON(&in) != nil || in.Password == "" || len(in.Password) > 72 {
		fail(c, 400, "Enter your account's password and a new M-Pin")
		return
	}
	if words := pinProblem(in.Pin); words != "" {
		fail(c, 400, words)
		return
	}
	u, s, ctx := actor(c), c.MustGet("session").(Session), c.Request.Context()
	if s.Device == "" {
		fail(c, 409, "Sign out and in again on this device first")
		return
	}
	var company Company
	if err := a.readCompany(ctx, u.TenantID, &company); err != nil {
		dbError(c, err)
		return
	}
	fails := failKey(c.ClientIP(), "firm:"+u.ID)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong passwords. Try again in 15 minutes.")
		return
	}
	if !accountPassword(u, in.Password) {
		a.countFail(ctx, fails)
		fail(c, 422, "Your account's password is not right")
		return
	}
	_ = a.redis.Del(ctx, fails).Err()
	if err := a.savePin(ctx, c, u, company, s.Device, in.Pin); err != nil {
		dbError(c, err)
		return
	}
	a.changed(u.TenantID, "devices", "")
	ok(c, 200, "M-Pin saved on this device. Sign in here with it to "+company.Name+"; your other companies take their own M-Pin.", nil)
}

// removePin removes one M-Pin of one of the person's devices. This device's always; another's, like signing it
// out, only from the main device once there is one.
func (a *App) removePin(c *gin.Context) {
	u, s, ctx := actor(c), c.MustGet("session").(Session), c.Request.Context()
	var p MPin
	if err := a.db.Collection("mpins").FindOne(ctx, bson.M{"ref": c.Param("id"), "uid": u.ID}).Decode(&p); errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "This M-Pin is already removed")
		return
	} else if err != nil {
		dbError(c, err)
		return
	}
	if p.Device != s.Device && u.MainDevice != "" && s.Device != u.MainDevice {
		fail(c, 403, "Only your main device can remove the M-Pin of another device")
		return
	}
	name := deviceName(p.Agent)
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": p.ID, "ref": p.Ref}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, u.Name+" removed the M-Pin on "+name, map[string]any{"mpin": true, "device": name, "companyId": p.TenantID}, map[string]any{"mpin": false})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "M-Pin removed from "+name, nil)
}
