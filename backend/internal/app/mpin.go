package app

import (
	"context"
	"errors"
	"fmt"
	"regexp"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

// M-Pin: a saved device signs in with a short number instead of the password. The M-Pin belongs to one
// device, the browser holding the device cookie (devices.go), and works on that device alone: the server
// keeps it under the device's ID, which no other browser has. A device holds one M-Pin, for one account; saving
// another replaces it. Saving one takes the password. Five wrong tries in a row remove it, and so do signing
// that device out from another one, a password reset by email and a password change (on the other devices).
// Signing out on the device itself keeps it: that is when it is used.

const maxPinTries = 5

var pinPattern = regexp.MustCompile(`^[0-9]{4,6}$`)

type MPin struct {
	Device   string    `bson:"_id"` // the hash of the device cookie, as sessions store it
	Ref      string    `bson:"ref"` // the ID the devices list shows, so the device's own ID never leaves the server
	UserID   string    `bson:"uid"`
	TenantID string    `bson:"tid"` // the account's own company: deleting the company removes its M-Pins
	Hash     string    `bson:"pin_h"`
	Length   int       `bson:"len"`
	Fails    int       `bson:"fails,omitempty"`
	Agent    string    `bson:"agent,omitempty"`
	IP       string    `bson:"ip,omitempty"`
	At       time.Time `bson:"c_at"`
	Used     time.Time `bson:"used,omitempty"`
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

// savePin keeps a new M-Pin for this device and person, in place of any M-Pin the device had.
func (a *App) savePin(ctx context.Context, c *gin.Context, u User, device, pin string) error {
	hash, err := bcrypt.GenerateFromPassword([]byte(pin), bcrypt.DefaultCost)
	if err != nil {
		return err
	}
	agent := c.Request.UserAgent()
	if len(agent) > 300 {
		agent = agent[:300]
	}
	p := MPin{Device: device, Ref: uuid.NewString(), UserID: u.ID, TenantID: u.TenantID, Hash: string(hash), Length: len(pin), Agent: agent, IP: c.ClientIP(), At: time.Now().UTC()}
	return a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("mpins").ReplaceOne(ctx, bson.M{"_id": device}, p, options.Replace().SetUpsert(true)); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "saved M-Pin", "users", u.ID, u.Name+" saved an M-Pin on "+deviceName(agent), map[string]any{"mpin": false}, map[string]any{"mpin": true, "device": deviceName(agent)})
	})
}

// dropPins removes M-Pins of a person (all of them, or all but the one on keep) after their password changed.
func (a *App) dropPins(ctx context.Context, userID, keep string) error {
	filter := bson.M{"uid": userID}
	if keep != "" {
		filter["_id"] = bson.M{"$ne": keep}
	}
	_, err := a.db.Collection("mpins").DeleteMany(ctx, filter)
	return err
}

// pinsOf reads a person's M-Pins by device.
func (a *App) pinsOf(ctx context.Context, userID string) (map[string]MPin, error) {
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"uid": userID}, options.Find().SetProjection(bson.M{"pin_h": 0}))
	if err != nil {
		return nil, err
	}
	var list []MPin
	if err = cur.All(ctx, &list); err != nil {
		return nil, err
	}
	out := map[string]MPin{}
	for _, p := range list {
		out[p.Device] = p
	}
	return out, nil
}

// pinStatus tells the sign-in page whether this device has an M-Pin, and whose, so it can ask for it.
func (a *App) pinStatus(c *gin.Context) {
	ctx, device := c.Request.Context(), deviceOf(c)
	var p MPin
	var u User
	var company Company
	if device == "" || a.db.Collection("mpins").FindOne(ctx, bson.M{"_id": device}).Decode(&p) != nil ||
		a.db.Collection("users").FindOne(ctx, bson.M{"_id": p.UserID, "active": true}).Decode(&u) != nil {
		ok(c, 200, "No M-Pin on this device", gin.H{"set": false})
		return
	}
	_ = a.db.Collection("companies").FindOne(ctx, bson.M{"_id": u.TenantID}, options.FindOne().SetProjection(bson.M{"name": 1})).Decode(&company)
	ok(c, 200, "This device has an M-Pin", gin.H{"set": true, "name": u.Name, "company": company.Name, "length": p.Length})
}

// pinLogin signs in on this device with its M-Pin. Each try counts before the M-Pin is checked, so tries sent
// side by side cannot get past the limit; the right M-Pin starts the count again.
func (a *App) pinLogin(c *gin.Context) {
	var in struct {
		Pin  string `json:"pin"`
		Keep bool   `json:"keep"` // stop the deletion of an account in its lock-in, as at sign-in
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
	var p MPin
	err := a.db.Collection("mpins").FindOneAndUpdate(ctx, bson.M{"_id": device}, bson.M{"$inc": bson.M{"fails": 1}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&p)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "No M-Pin is saved on this device. Sign in with your password.")
		return
	} else if err != nil {
		dbError(c, err)
		return
	}
	gone := func(words string) {
		_, _ = a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": device, "ref": p.Ref})
		fail(c, 410, words)
	}
	if p.Fails > maxPinTries {
		gone("This M-Pin was removed after too many wrong tries. Sign in with your password.")
		return
	}
	var u User
	var company Company
	if err = a.db.Collection("users").FindOne(ctx, bson.M{"_id": p.UserID, "active": true}).Decode(&u); errors.Is(err, mongo.ErrNoDocuments) {
		gone("The account of this M-Pin is no longer active. Sign in with your password.")
		return
	} else if err != nil {
		dbError(c, err)
		return
	}
	if err = a.db.Collection("companies").FindOne(ctx, bson.M{"_id": u.TenantID}).Decode(&company); err != nil {
		dbError(c, err)
		return
	}
	if bcrypt.CompareHashAndPassword([]byte(p.Hash), []byte(in.Pin)) != nil {
		left := maxPinTries - p.Fails
		if left <= 0 {
			asUser(c, u)
			_ = a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, "The M-Pin on "+deviceName(p.Agent)+" was removed after "+fmt.Sprint(maxPinTries)+" wrong tries", map[string]any{"mpin": true}, map[string]any{"mpin": false})
			gone(fmt.Sprintf("Wrong M-Pin %d times, so it is removed from this device. Sign in with your password.", maxPinTries))
			return
		}
		tries := "tries"
		if left == 1 {
			tries = "try"
		}
		fail(c, 401, fmt.Sprintf("Wrong M-Pin. %d %s left before it is removed from this device.", left, tries))
		return
	}
	if _, err = a.db.Collection("mpins").UpdateOne(ctx, bson.M{"_id": device, "ref": p.Ref}, bson.M{"$set": bson.M{"fails": 0, "used": time.Now().UTC()}}); err != nil {
		dbError(c, err)
		return
	}
	if !a.lockIn(c, &u, &company, in.Keep) {
		return
	}
	if old, e := c.Cookie("annexprime_session"); e == nil {
		_ = a.redis.Del(ctx, sessionKey(old)).Err()
	}
	a.newSession(c, u, company)
}

// forgetPin removes this device's M-Pin from the sign-in page, for whoever holds the device.
func (a *App) forgetPin(c *gin.Context) {
	ctx, device := c.Request.Context(), deviceOf(c)
	var p MPin
	if device == "" || a.db.Collection("mpins").FindOneAndDelete(ctx, bson.M{"_id": device}).Decode(&p) != nil {
		ok(c, 200, "No M-Pin on this device", nil)
		return
	}
	var u User
	if a.db.Collection("users").FindOne(ctx, bson.M{"_id": p.UserID}).Decode(&u) == nil {
		asUser(c, u)
		_ = a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, u.Name+" removed the M-Pin on "+deviceName(p.Agent)+" from the sign-in page", map[string]any{"mpin": true}, map[string]any{"mpin": false})
		a.changed(u.TenantID, "devices", "")
	}
	ok(c, 200, "M-Pin removed from this device", nil)
}

// setPin saves or changes the M-Pin of the device signed in now, once the password checks out.
func (a *App) setPin(c *gin.Context) {
	var in struct {
		Pin      string `json:"pin"`
		Password string `json:"password"`
	}
	if c.ShouldBindJSON(&in) != nil || in.Password == "" || len(in.Password) > 72 {
		fail(c, 400, "Enter your password and a new M-Pin")
		return
	}
	if words := pinProblem(in.Pin); words != "" {
		fail(c, 400, words)
		return
	}
	u, s := actor(c), c.MustGet("session").(Session)
	if s.Device == "" {
		fail(c, 409, "Sign out and in again on this device first")
		return
	}
	if bcrypt.CompareHashAndPassword([]byte(u.PasswordHash), []byte(in.Password)) != nil {
		fail(c, 422, "Your password is not right")
		return
	}
	if err := a.savePin(c.Request.Context(), c, u, s.Device, in.Pin); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "M-Pin saved. Sign in on this device with it.", nil)
}

// removePin removes the M-Pin of one of the person's devices. This device's always; another's, like signing it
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
		if _, e := a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": p.Device, "ref": p.Ref}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, u.Name+" removed the M-Pin on "+name, map[string]any{"mpin": true, "device": name}, map[string]any{"mpin": false})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "M-Pin removed from "+name, nil)
}
