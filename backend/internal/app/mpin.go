package app

import (
	"cmp"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"crypto/x509"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"io/fs"
	"log"
	"math/big"
	"os"
	"path/filepath"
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
	"golang.org/x/crypto/argon2"
)

// M-Pin (rebuilt 2026-11-14). A device signs in and switches company with a 6-digit M-Pin: one per company it is added
// for, set only under Settings → Devices, with the account's password and nothing else. Every company of the account
// may be added to a device, or only some: the sign-in page and the company switch of a device offer the ones added to
// it. Every switch asks for the M-Pin of the company switched to; the registered company also opens with the password.
//
// What guards it, layer on layer:
//   - Device key. The browser makes an ECDSA P-256 key pair once and keeps it in IndexedDB with its private half not
//     exportable (frontend devicekey.ts); the server keeps the public half with each M-Pin of that device. Every use
//     signs a one-time challenge (90 seconds, used once, given to this device cookie only) with it, so an M-Pin, a copied
//     cookie or a replayed request is no use without that browser. A request that fails it counts no try.
//   - Hash. The digits are stored as Argon2id over an HMAC under a server key kept out of the database (MPIN_KEY), with
//     the device and company in it and a salt of its own: a copy of the database alone cannot be guessed offline, and no
//     two M-Pins share a hash. A server key changed since an M-Pin was saved retires it (kid).
//   - Tries. Each try is counted before it is checked; five wrong in a row remove that M-Pin from the device. One unused
//     for 90 days expires. Weak M-Pins (runs, repeats, the most guessed) are refused.
//   - Age. Every M-Pin expires 60 days after it was set (pinMaxAge), used or not, so it is changed at least every 60
//     days; a change must pick new digits, not the ones it has. Settings → Devices shows each one's expiry date and
//     warns in its last week; the sign-in page says when this device's M-Pins expired.
//   - Record. Adding, changing and removing one, and each removed after wrong tries, is in the activity log; adding or
//     changing one emails the account.
// A device keeps the M-Pins of one account. They go when the device is signed out from another device, on a password
// reset by email (all) or change (all but this device), and with "Forget this device" on its sign-in page.

const (
	maxPinTries = 5
	pinIdle     = 90 * 24 * time.Hour
	pinMaxAge   = 60 * 24 * time.Hour // an M-Pin is changed at least this often
	pinVersion  = 2
	pinNonceTTL = 90 * time.Second
)

var pinPattern = regexp.MustCompile(`^[0-9]{6}$`)

type MPin struct {
	ID       string    `bson:"_id"` // pinKey: the device and the company
	Device   string    `bson:"dev"` // the hash of the device cookie, as sessions store it
	Ref      string    `bson:"ref"` // the ID the devices list shows, so the device's own ID never leaves the server
	UserID   string    `bson:"uid"`
	TenantID string    `bson:"tid"` // the company it opens: deleting the company removes its M-Pins
	Key      string    `bson:"key"` // the device's public key, SPKI DER in base64
	Hash     []byte    `bson:"hash"`
	Salt     []byte    `bson:"salt"`
	KeyID    string    `bson:"kid"` // the server key it was hashed under
	Version  int       `bson:"v"`
	Fails    int       `bson:"fails,omitempty"`
	Agent    string    `bson:"agent,omitempty"`
	IP       string    `bson:"ip,omitempty"`
	At       time.Time `bson:"c_at"`
	Used     time.Time `bson:"used,omitempty"`
}

// pinKey is the ID of the M-Pin a device keeps for one company.
func pinKey(device, tid string) string { return device + ":" + tid }

// lastUse: when an M-Pin was last used, or saved.
func (p MPin) lastUse() time.Time {
	if p.Used.After(p.At) {
		return p.Used
	}
	return p.At
}

// pinAged: an M-Pin set more than pinMaxAge ago, which has to be changed.
func (p MPin) pinAged() bool { return time.Since(p.At) > pinMaxAge }

// expiresAt: when an M-Pin stops opening, if it is not changed first: 60 days after it was set, or sooner when it
// goes unused for pinIdle.
func (p MPin) expiresAt() time.Time {
	age, idle := p.At.Add(pinMaxAge), p.lastUse().Add(pinIdle)
	if idle.Before(age) {
		return idle
	}
	return age
}

// pinLive: an M-Pin that still opens: hashed under this server key, set within pinMaxAge and used within pinIdle.
func (a *App) pinLive(p MPin) bool {
	return p.Version == pinVersion && p.KeyID == a.pinSecretID && !p.pinAged() && time.Since(p.lastUse()) <= pinIdle
}

// loadPinSecret reads the server key M-Pins are hashed under: MPIN_KEY (64 hex characters, in .env and never in the
// database), or when that is blank the key in mpin.key next to the backups folder, made there once.
func loadPinSecret(cfg Config) ([]byte, string, error) {
	text := strings.TrimSpace(cfg.PinSecret)
	if text == "" {
		path := filepath.Join(filepath.Dir(filepath.Clean(cfg.BackupDir)), "mpin.key")
		data, err := os.ReadFile(path)
		switch {
		case err == nil:
			text = strings.TrimSpace(string(data))
		case errors.Is(err, fs.ErrNotExist):
			text = randomToken()
			if err = os.MkdirAll(filepath.Dir(path), 0o700); err == nil {
				err = os.WriteFile(path, []byte(text+"\n"), 0o600)
			}
			if err != nil {
				return nil, "", fmt.Errorf("M-Pin key: set MPIN_KEY in .env, or let the API write %s: %w", path, err)
			}
			log.Printf("M-Pin key: MPIN_KEY is blank, so one was made in %s; keep it with the server", path)
		default:
			return nil, "", fmt.Errorf("M-Pin key: reading %s: %w", path, err)
		}
	}
	key, err := hex.DecodeString(text)
	if err != nil || len(key) < 32 {
		return nil, "", fmt.Errorf("MPIN_KEY must be at least 64 hex characters")
	}
	mac := hmac.New(sha256.New, key)
	mac.Write([]byte("annexprime-mpin-key-id"))
	return key, hex.EncodeToString(mac.Sum(nil))[:16], nil
}

// pinsV2 retires, once at start-up, the M-Pins from before the rebuild: device M-Pins without a device key and the
// one M-Pin each firm had for every device. Each company is added to each device again under Settings → Devices.
func (a *App) pinsV2(ctx context.Context) {
	if res, err := a.db.Collection("mpins").DeleteMany(ctx, bson.M{"v": bson.M{"$ne": pinVersion}}); err != nil {
		log.Printf("M-Pins: removing the old ones failed: %v", err)
	} else if res.DeletedCount > 0 {
		log.Printf("M-Pins: %d M-Pins from before device keys removed; add companies to each device again under Settings → Devices", res.DeletedCount)
	}
	if res, err := a.db.Collection("companies").UpdateMany(ctx, bson.M{"$or": bson.A{bson.M{"pin_h": bson.M{"$exists": true}}, bson.M{"pin_n": bson.M{"$exists": true}}}}, bson.M{"$unset": bson.M{"pin_h": "", "pin_n": ""}}); err != nil {
		log.Printf("M-Pins: removing the firms' own M-Pins failed: %v", err)
	} else if res.ModifiedCount > 0 {
		log.Printf("M-Pins: %d firms' shared M-Pins removed; each device now keeps its own M-Pin per company", res.ModifiedCount)
	}
}

// commonPins are among the 6-digit PINs people choose most, so they are guessed first.
var commonPins = map[string]bool{}

func init() {
	for _, p := range strings.Fields("112233 159753 147258 258369 369258 789456 456123 123321 112211 100200 102030 147852 159357 963852 741852 852963 135790 246810 123654 147369 159951 951753 753951 110011 001122 998877 778899 123789 987123 142536 102938 192837 999000 000999 123000 000123 111222 222111 101101 696969 131313 520520 007007 786786") {
		commonPins[p] = true
	}
}

// pinProblem says what is wrong with a new M-Pin: 6 digits, not a run, not a repeat, not one of the most guessed.
func pinProblem(pin string) string {
	if !pinPattern.MatchString(pin) {
		return "The M-Pin must be 6 digits"
	}
	same, up, down := true, true, true
	for i := 1; i < len(pin); i++ {
		d := int(pin[i]) - int(pin[i-1])
		same, up, down = same && d == 0, up && (d == 1 || d == -9), down && (d == -1 || d == 9)
	}
	switch {
	case same || up || down:
		return "Choose an M-Pin that is not a run like 111111 or 123456"
	case pin == strings.Repeat(pin[:2], 3) || pin == strings.Repeat(pin[:3], 2):
		return "Choose an M-Pin that is not a repeat like 121212 or 123123"
	case commonPins[pin]:
		return "That M-Pin is among the most guessed; choose another"
	}
	return ""
}

// pinHash is how an M-Pin is kept: Argon2id over an HMAC under the server key of the device, company and digits.
func (a *App) pinHash(device, company, pin string, salt []byte) []byte {
	mac := hmac.New(sha256.New, a.pinSecret)
	mac.Write([]byte("annexprime-mpin-v2\x00" + device + "\x00" + company + "\x00" + pin))
	return argon2.IDKey(mac.Sum(nil), salt, 2, 19*1024, 1, 32)
}

// asUser lets the audit name a person on a call that has no session yet (signing in, the sign-in page).
func asUser(c *gin.Context, u User) {
	c.Set("session", Session{UserID: u.ID, TenantID: u.TenantID})
	c.Set("user", u)
}

func pinNonceKey(nonce string) string { return "annexprime:mpin-nonce:" + nonce }

// pinChallenge: POST /auth/mpin/challenge, a one-time challenge for this device to sign with its key before it uses or
// saves an M-Pin.
func (a *App) pinChallenge(c *gin.Context) {
	nonce, device := randomToken(), a.deviceID(c)
	if err := a.redis.Set(c.Request.Context(), pinNonceKey(nonce), device, pinNonceTTL).Err(); err != nil {
		fail(c, 503, "Could not start the M-Pin check; try again")
		return
	}
	ok(c, 200, "Sign this with the device key", gin.H{"nonce": nonce})
}

var errDeviceKey = errors.New("not a P-256 public key")

// parseDeviceKey reads a device's public key as the browser exports it (SPKI, base64): P-256 only.
func parseDeviceKey(key string) (*ecdsa.PublicKey, error) {
	der, err := base64.StdEncoding.DecodeString(key)
	if err != nil || len(der) == 0 || len(der) > 200 {
		return nil, errDeviceKey
	}
	k, err := x509.ParsePKIXPublicKey(der)
	if err != nil {
		return nil, errDeviceKey
	}
	pub, isEC := k.(*ecdsa.PublicKey)
	if !isEC || pub.Curve != elliptic.P256() {
		return nil, errDeviceKey
	}
	return pub, nil
}

// pinProof checks that this browser signed challenge nonce, for purpose and subject (the company, or the companies an
// M-Pin is saved for), with the private half of key. The challenge is used up whatever the answer, and must have been
// given to this device.
func (a *App) pinProof(ctx context.Context, device, key, purpose, subject, nonce, sig string) bool {
	if device == "" || len(nonce) != 64 || sig == "" {
		return false
	}
	pipe := a.redis.TxPipeline()
	get := pipe.Get(ctx, pinNonceKey(nonce))
	pipe.Del(ctx, pinNonceKey(nonce))
	if _, err := pipe.Exec(ctx); err != nil && !errors.Is(err, redis.Nil) {
		return false
	}
	owner, err := get.Result()
	if err != nil || subtle.ConstantTimeCompare([]byte(owner), []byte(device)) != 1 {
		return false
	}
	pub, err := parseDeviceKey(key)
	if err != nil {
		return false
	}
	raw, err := base64.StdEncoding.DecodeString(sig)
	if err != nil || len(raw) != 64 {
		return false
	}
	digest := sha256.Sum256([]byte("annexprime-mpin|" + purpose + "|" + nonce + "|" + subject))
	return ecdsa.Verify(pub, digest[:], new(big.Int).SetBytes(raw[:32]), new(big.Int).SetBytes(raw[32:]))
}

// PinTry is what a device sends to use an M-Pin: the digits, and the challenge it signed with its key.
type PinTry struct {
	Pin   string `json:"mpin"`
	Nonce string `json:"nonce"`
	Sig   string `json:"sig"`
}

// dropPin removes one M-Pin, and records why when the person is known.
func (a *App) dropPin(c *gin.Context, p MPin, why string) {
	ctx := c.Request.Context()
	if _, err := a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": p.ID, "ref": p.Ref}); err != nil {
		log.Printf("M-Pin: removing %s failed: %v", p.Ref, err)
	}
	if why == "" {
		return
	}
	if _, signedIn := c.Get("user"); !signedIn {
		var u User
		if a.db.Collection("users").FindOne(ctx, bson.M{"_id": p.UserID}).Decode(&u) != nil {
			return
		}
		asUser(c, u)
	}
	_ = a.auditChange(ctx, c, "removed M-Pin", "users", p.UserID, why, map[string]any{"mpin": true, "device": deviceName(p.Agent), "companyId": p.TenantID}, map[string]any{"mpin": false})
}

// pinCheck checks one M-Pin try of this device for company: the device's signature first (failing it counts no try:
// whoever sent it has no M-Pin to guess), then the digits, counted before they are checked so tries sent side by side
// cannot pass the limit. It writes the answer when the M-Pin does not open: 404 none here, 403 the device key did not
// sign, 410 gone (expired, too many wrong, a new server key), and wrong (401 at sign-in, 422 on a switch, which must
// not sign out) with the tries left.
func (a *App) pinCheck(c *gin.Context, device, company, purpose string, in PinTry, wrong int) (MPin, bool) {
	ctx := c.Request.Context()
	var p MPin
	if !pinPattern.MatchString(in.Pin) {
		fail(c, 400, "Enter the 6-digit M-Pin")
		return p, false
	}
	if device == "" {
		fail(c, 404, "This device has no M-Pin. Use the password.")
		return p, false
	}
	err := a.db.Collection("mpins").FindOne(ctx, bson.M{"_id": pinKey(device, company)}).Decode(&p)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "This company has no M-Pin on this device. Add it under Settings → Devices.")
		return p, false
	} else if err != nil {
		dbError(c, err)
		return p, false
	}
	if !a.pinProof(ctx, device, p.Key, purpose, company, in.Nonce, in.Sig) {
		a.strike(c, strikeKey, "an M-Pin not signed by the device's own key")
		fail(c, 403, "This browser could not prove it is the device the M-Pin was saved on. Try again; if it keeps failing, use the password and add the M-Pin again.")
		return p, false
	}
	if !a.pinLive(p) {
		if p.pinAged() {
			a.dropPin(c, p, "The M-Pin on "+deviceName(p.Agent)+" expired 60 days after it was set")
			fail(c, 410, "This M-Pin expired: M-Pins are changed every 60 days. Sign in with the password, then set a new M-Pin under Settings → Devices.")
			return p, false
		}
		a.dropPin(c, p, "The M-Pin on "+deviceName(p.Agent)+" expired")
		fail(c, 410, "This M-Pin has expired. Use the password, then add the M-Pin again under Settings → Devices.")
		return p, false
	}
	err = a.db.Collection("mpins").FindOneAndUpdate(ctx, bson.M{"_id": p.ID, "ref": p.Ref}, bson.M{"$inc": bson.M{"fails": 1}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&p)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 410, "This M-Pin was just removed. Use the password.")
		return p, false
	} else if err != nil {
		dbError(c, err)
		return p, false
	}
	if p.Fails > maxPinTries {
		a.dropPin(c, p, "")
		fail(c, 410, "This M-Pin was removed after too many wrong tries. Use the password.")
		return p, false
	}
	if subtle.ConstantTimeCompare(a.pinHash(device, company, in.Pin, p.Salt), p.Hash) != 1 {
		left := maxPinTries - p.Fails
		if left <= 0 {
			a.dropPin(c, p, fmt.Sprintf("The M-Pin on %s was removed after %d wrong tries", deviceName(p.Agent), maxPinTries))
			fail(c, 410, fmt.Sprintf("Wrong M-Pin %d times, so it is removed from this device. Use the password.", maxPinTries))
			return p, false
		}
		fail(c, wrong, fmt.Sprintf("Wrong M-Pin. %d %s left before it is removed from this device.", left, map[bool]string{true: "try", false: "tries"}[left == 1]))
		return p, false
	}
	if _, err = a.db.Collection("mpins").UpdateOne(ctx, bson.M{"_id": p.ID, "ref": p.Ref}, bson.M{"$set": bson.M{"fails": 0, "used": time.Now().UTC()}}); err != nil {
		dbError(c, err)
		return p, false
	}
	return p, true
}

// devicePinList reads the live M-Pins a device keeps, the newest used first, and removes those that no longer open.
// aged: one removed was past pinMaxAge, so the sign-in page can say why it is gone.
func (a *App) devicePinList(ctx context.Context, device string) (pins []MPin, aged bool, err error) {
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"dev": device}, options.Find().SetProjection(bson.M{"hash": 0, "salt": 0}))
	if err != nil {
		return nil, false, err
	}
	var all []MPin
	if err = cur.All(ctx, &all); err != nil {
		return nil, false, err
	}
	out, dead := []MPin{}, []string{}
	for _, p := range all {
		if a.pinLive(p) {
			out = append(out, p)
		} else {
			dead = append(dead, p.ID)
			aged = aged || (p.Version == pinVersion && p.KeyID == a.pinSecretID && p.pinAged())
		}
	}
	if len(dead) > 0 {
		_, _ = a.db.Collection("mpins").DeleteMany(ctx, bson.M{"_id": bson.M{"$in": dead}})
	}
	slices.SortFunc(out, func(x, y MPin) int { return y.lastUse().Compare(x.lastUse()) })
	return out, aged, nil
}

// devicePins: the companies of a person's account this device has a live M-Pin for.
func (a *App) devicePins(ctx context.Context, userID, device string) map[string]MPin {
	out := map[string]MPin{}
	if device == "" {
		return out
	}
	pins, _, err := a.devicePinList(ctx, device)
	if err != nil {
		return out
	}
	for _, p := range pins {
		if p.UserID == userID {
			out[p.TenantID] = p
		}
	}
	return out
}

// PinCompany is one company the sign-in page of a device offers: it has an M-Pin on this device.
type PinCompany struct {
	ID        string    `json:"id"`
	Name      string    `json:"name"`
	Main      bool      `json:"main"`
	ExpiresAt time.Time `json:"expiresAt"` // when its M-Pin expires unless changed first
}

// pinStatus: GET /auth/mpin, whether this device keeps M-Pins, whose, and the companies they open, the one the account
// worked in last first, then the account's order.
func (a *App) pinStatus(c *gin.Context) {
	ctx, device := c.Request.Context(), deviceOf(c)
	aged := false
	none := func() { ok(c, 200, "No M-Pin on this device", gin.H{"set": false, "expired": aged}) }
	if device == "" {
		none()
		return
	}
	pins, aged, err := a.devicePinList(ctx, device)
	if err != nil || len(pins) == 0 {
		none()
		return
	}
	var u User
	if a.db.Collection("users").FindOne(ctx, bson.M{"_id": pins[0].UserID}).Decode(&u) != nil || !u.Active {
		none()
		return
	}
	companies, err := a.firmCompanies(ctx, u)
	if err != nil {
		none()
		return
	}
	list := []PinCompany{}
	for _, f := range companies {
		if f.Private {
			continue
		}
		if i := slices.IndexFunc(pins, func(p MPin) bool { return p.UserID == u.ID && p.TenantID == f.ID }); i >= 0 {
			list = append(list, PinCompany{ID: f.ID, Name: f.Name, Main: f.ID == u.TenantID, ExpiresAt: pins[i].expiresAt()})
		}
	}
	// The one worked in last moves to the front; it is read before Delete clears the slot it leaves.
	if i := slices.IndexFunc(list, func(x PinCompany) bool { return x.ID == u.LastFirm }); i > 0 {
		first := list[i]
		list = append([]PinCompany{first}, slices.Delete(list, i, i+1)...)
	}
	if len(list) == 0 {
		none()
		return
	}
	ok(c, 200, "This device has M-Pins", gin.H{"set": true, "name": u.Name, "companies": list, "expired": aged})
}

// pinLogin: POST /auth/mpin {company, mpin, nonce, sig, keep}, signs in on this device to one company with the M-Pin
// this device keeps for it, and works there.
func (a *App) pinLogin(c *gin.Context) {
	var in struct {
		PinTry
		Company string `json:"company"`
		Keep    bool   `json:"keep"` // stop the deletion of an account in its lock-in, as at sign-in
	}
	if c.ShouldBindJSON(&in) != nil || in.Company == "" || len(in.Company) > 64 {
		fail(c, 400, "Pick a company and enter its 6-digit M-Pin")
		return
	}
	// The master console signs in with the password and its emailed code alone; hostGate keeps this route off it,
	// and this holds should a route move.
	if a.onMaster(c) {
		fail(c, 404, "Not found")
		return
	}
	ctx, device := c.Request.Context(), deviceOf(c)
	p, opened := a.pinCheck(c, device, in.Company, "signin", in.PinTry, 401)
	if !opened {
		return
	}
	var u User
	if err := a.db.Collection("users").FindOne(ctx, bson.M{"_id": p.UserID}).Decode(&u); err != nil || !u.Active {
		_, _ = a.db.Collection("mpins").DeleteMany(ctx, bson.M{"dev": device})
		fail(c, 410, "The account of this M-Pin is no longer active. Sign in with your password.")
		return
	}
	asUser(c, u)
	if !slices.Contains(firmIDs(u), in.Company) {
		a.dropPin(c, p, "An M-Pin of a company no longer on the account was removed")
		fail(c, 404, "This company is no longer on the account. Pick another one, or sign in with your password.")
		return
	}
	var company Company
	if err := a.readCompany(ctx, in.Company, &company); err != nil {
		dbError(c, err)
		return
	}
	if company.Private {
		a.dropPin(c, p, "An M-Pin of a private company was removed")
		fail(c, 423, company.Name+" is private: sign in with its own password")
		return
	}
	if in.Keep && (u.DeleteAt != nil || company.DeleteAt != nil) {
		fail(c, 423, "Sign in with your password to keep your account.")
		return
	}
	if !a.lockIn(c, &u, &company, in.Keep) {
		return
	}
	if old, e := c.Cookie("annexprime_session"); e == nil && len(old) == 64 {
		_ = a.redis.Del(ctx, sessionKey(old)).Err()
		_ = a.redis.SRem(ctx, userSessionsKey(u.ID), sessionKey(old)).Err()
	}
	a.newSession(c, u, company, company.ID == u.TenantID)
}

// forgetPin: DELETE /auth/mpin, removes every M-Pin of this device from its sign-in page, for whoever holds it.
func (a *App) forgetPin(c *gin.Context) {
	ctx, device := c.Request.Context(), deviceOf(c)
	if device == "" {
		ok(c, 200, "No M-Pin on this device", nil)
		return
	}
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"dev": device}, options.Find().SetProjection(bson.M{"hash": 0, "salt": 0}))
	var pins []MPin
	if err != nil || cur.All(ctx, &pins) != nil || len(pins) == 0 {
		ok(c, 200, "No M-Pin on this device", nil)
		return
	}
	if _, err = a.db.Collection("mpins").DeleteMany(ctx, bson.M{"dev": device}); err != nil {
		dbError(c, err)
		return
	}
	var u User
	if a.db.Collection("users").FindOne(ctx, bson.M{"_id": pins[0].UserID}).Decode(&u) == nil {
		asUser(c, u)
		_ = a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, u.Name+" removed "+fmt.Sprint(len(pins))+" M-Pin(s) on "+deviceName(pins[0].Agent)+" from its sign-in page", map[string]any{"mpin": true}, map[string]any{"mpin": false})
		a.changed(u.TenantID, "devices", "")
	}
	ok(c, 200, "This device is forgotten: it signs in with the password now", nil)
}

// setPin: POST /devices/mpin {companies, mpin, password, key, nonce, sig}, adds the company worked in to this device
// with a new M-Pin, or changes its, once the account's password checks out (the password is all it takes, not the old
// M-Pin). A company adds only itself: another of the account's companies is added from inside it, once switched to
// (switchFirm takes the account's password while it has no M-Pin here). key is this browser's device key, and the
// signed challenge shows the browser holds its private half. M-Pins on this device of another account, or under
// another device key (the browser lost its key), go.
func (a *App) setPin(c *gin.Context) {
	var in struct {
		PinTry
		Companies []string `json:"companies"`
		Password  string   `json:"password"`
		Key       string   `json:"key"`
	}
	if c.ShouldBindJSON(&in) != nil || in.Password == "" || len(in.Password) > 72 || len(in.Companies) == 0 || len(in.Companies) > maxFirms {
		fail(c, 400, "Pick the companies, and enter your account's password and a new M-Pin")
		return
	}
	if words := pinProblem(in.Pin); words != "" {
		fail(c, 400, words)
		return
	}
	u, s, ctx := actor(c), c.MustGet("session").(Session), c.Request.Context()
	if s.Device == "" || deviceOf(c) != s.Device {
		fail(c, 409, "Sign out and in again on this device first")
		return
	}
	companies, err := a.firmCompanies(ctx, u)
	if err != nil {
		dbError(c, err)
		return
	}
	picked := []Company{}
	for _, id := range in.Companies {
		i := slices.IndexFunc(companies, func(f Company) bool { return f.ID == id })
		if i < 0 {
			fail(c, 404, "A company you picked is not on your account")
			return
		}
		if companies[i].Private {
			fail(c, 409, companies[i].Name+" is private: it has no M-Pin and opens only with its own password")
			return
		}
		if id != s.TenantID {
			fail(c, 409, "Switch to "+companies[i].Name+" first: a company is added to this device from inside it")
			return
		}
		if !slices.ContainsFunc(picked, func(f Company) bool { return f.ID == id }) {
			picked = append(picked, companies[i])
		}
	}
	if _, err = parseDeviceKey(in.Key); err != nil {
		fail(c, 400, "This browser's device key is not valid. Reload the page and try again.")
		return
	}
	fails := failKey(c.ClientIP(), "firm:"+u.ID)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong passwords. Try again in 15 minutes.")
		return
	}
	if !accountPassword(a.withHash(ctx, u), in.Password) {
		a.countFail(ctx, fails)
		fail(c, 422, "Your account's password is not right")
		return
	}
	_ = a.redis.Del(ctx, fails).Err()
	if !a.pinProof(ctx, s.Device, in.Key, "save", strings.Join(in.Companies, ","), in.Nonce, in.Sig) {
		a.strike(c, strikeKey, "an M-Pin saved without proof of the device key")
		fail(c, 403, "This browser could not prove it holds its device key. Reload the page and try again.")
		return
	}
	agent := c.Request.UserAgent()
	if len(agent) > 300 {
		agent = agent[:300]
	}
	device, now, names := s.Device, time.Now().UTC(), []string{}
	existingPins := a.devicePins(ctx, u.ID, device)
	type saved struct {
		pin  MPin
		had  bool
		name string
	}
	list := []saved{}
	for _, f := range picked {
		// Every company on this device must use a distinct 6-digit M-Pin so no two companies share the same PIN.
		for cid, other := range existingPins {
			if cid == f.ID || !a.pinLive(other) {
				continue
			}
			if subtle.ConstantTimeCompare(a.pinHash(device, cid, in.Pin, other.Salt), other.Hash) == 1 {
				fail(c, 409, "Another company on this device already uses this M-Pin. Each company needs its own.")
				return
			}
		}
		salt := make([]byte, 16)
		if _, err = rand.Read(salt); err != nil {
			fail(c, 500, "Unable to secure the M-Pin")
			return
		}
		var old MPin
		had := a.db.Collection("mpins").FindOne(ctx, bson.M{"_id": pinKey(device, f.ID), "uid": u.ID, "key": in.Key}).Decode(&old) == nil
		// A change picks new digits: the M-Pin changed every 60 days is not the same one again.
		if had && a.pinLive(old) && subtle.ConstantTimeCompare(a.pinHash(device, f.ID, in.Pin, old.Salt), old.Hash) == 1 {
			fail(c, 400, "Choose a new M-Pin: that is the M-Pin "+f.Name+" has now on this device")
			return
		}
		list = append(list, saved{pin: MPin{ID: pinKey(device, f.ID), Device: device, Ref: uuid.NewString(), UserID: u.ID, TenantID: f.ID, Key: in.Key, Hash: a.pinHash(device, f.ID, in.Pin, salt), Salt: salt, KeyID: a.pinSecretID, Version: pinVersion, Agent: agent, IP: c.ClientIP(), At: now}, had: had, name: f.Name})
		names = append(names, f.Name)
	}
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("mpins").DeleteMany(ctx, bson.M{"dev": device, "$or": bson.A{bson.M{"uid": bson.M{"$ne": u.ID}}, bson.M{"key": bson.M{"$ne": in.Key}}}}); e != nil {
			return e
		}
		for _, x := range list {
			if _, e := a.db.Collection("mpins").ReplaceOne(ctx, bson.M{"_id": x.pin.ID}, x.pin, options.Replace().SetUpsert(true)); e != nil {
				return e
			}
			words := u.Name + " added " + x.name + " to " + deviceName(agent) + " with an M-Pin"
			if x.had {
				words = u.Name + " changed the M-Pin of " + x.name + " on " + deviceName(agent)
			}
			if e := a.auditChange(ctx, c, "saved M-Pin", "users", u.ID, words, map[string]any{"mpin": x.had}, map[string]any{"mpin": true, "device": deviceName(agent), "companyId": x.pin.TenantID}); e != nil {
				return e
			}
		}
		return nil
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.changed(u.TenantID, "devices", "")
	// The owner hears of every M-Pin saved, so one saved by someone who learned the password does not go unseen.
	ip, when, email := c.ClientIP(), now.In(istZone).Format("02 Jan 2006, 3:04 PM"), u.Email
	a.spawn("M-Pin email", func() {
		body := fmt.Sprintf("Hello %s,\r\n\r\nAn M-Pin was saved on %s (address %s) on %s IST for: %s.\r\n\r\nIf this was not you, sign in with your password, change it under Settings, Account, and remove that device's M-Pins under Settings, Devices and safety.\r\n", u.Name, deviceName(agent), ip, when, strings.Join(names, ", "))
		if e := a.mail(email, "M-Pin saved on "+deviceName(agent), body); e != nil {
			log.Printf("M-Pin email to %s failed: %v", email, e)
		}
	})
	ok(c, 200, "M-Pin saved on this device for "+strings.Join(names, ", "), nil)
}

// removePin: DELETE /devices/pins/:id, removes one M-Pin of one of the person's devices. This device's always;
// another's, like signing it out, only from the main device once there is one.
func (a *App) removePin(c *gin.Context) {
	u, s, ctx := actor(c), c.MustGet("session").(Session), c.Request.Context()
	var p MPin
	if err := a.db.Collection("mpins").FindOne(ctx, bson.M{"ref": c.Param("id"), "uid": u.ID}, options.FindOne().SetProjection(bson.M{"hash": 0, "salt": 0})).Decode(&p); errors.Is(err, mongo.ErrNoDocuments) {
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
	var company Company
	_ = a.readCompany(ctx, p.TenantID, &company)
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("mpins").DeleteOne(ctx, bson.M{"_id": p.ID, "ref": p.Ref}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "removed M-Pin", "users", u.ID, u.Name+" removed "+cmp.Or(company.Name, "a company")+" from "+name, map[string]any{"mpin": true, "device": name, "companyId": p.TenantID}, map[string]any{"mpin": false})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.changed(u.TenantID, "devices", "")
	ok(c, 200, cmp.Or(company.Name, "The company")+" removed from "+name, nil)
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

// pinsOf reads a person's live M-Pins by device.
func (a *App) pinsOf(ctx context.Context, userID string) (map[string][]MPin, error) {
	cur, err := a.db.Collection("mpins").Find(ctx, bson.M{"uid": userID}, options.Find().SetProjection(bson.M{"hash": 0, "salt": 0}).SetSort(bson.D{{Key: "c_at", Value: 1}}))
	if err != nil {
		return nil, err
	}
	var list []MPin
	if err = cur.All(ctx, &list); err != nil {
		return nil, err
	}
	out := map[string][]MPin{}
	for _, p := range list {
		if a.pinLive(p) {
			out[p.Device] = append(out[p.Device], p)
		}
	}
	return out, nil
}
