package app

import (
	"archive/zip"
	"context"
	"errors"
	"log"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"golang.org/x/crypto/bcrypt"
)

// Deleting an account takes two steps, the password and a code emailed to the account, and then a lock-in of
// deleteLockIn: the account is locked (every device signed out, sign-in refused) and is kept by signing in with
// "Keep my account" before the day it goes for good. An owner's account is the business: its data, files,
// backups and team all go with it. A team member's account goes alone.
const deleteLockIn = 15 * 24 * time.Hour

// dayLabel is a date as the person reads it: 20 Nov 2026.
func dayLabel(t time.Time) string { return t.In(time.FixedZone("IST", 19800)).Format("2 Jan 2006") }

// passwordIs checks the signed-in person's password for a step that cannot be undone.
func passwordIs(c *gin.Context, password string) bool {
	if password == "" || len(password) > 72 || bcrypt.CompareHashAndPassword([]byte(actor(c).PasswordHash), []byte(password)) != nil {
		fail(c, 422, "Your password is not right")
		return false
	}
	return true
}

// rootStays refuses to delete the root account: there is one in the server's whole life (see claimRoot), so
// deleting it would leave backups with no one.
func rootStays(c *gin.Context) bool {
	if actor(c).Root {
		fail(c, 409, "The root account of AnnexPrime cannot be deleted")
		return true
	}
	return false
}

// deleteCode is step one: the password is right, so the code for step two goes to the account's email.
func (a *App) deleteCode(c *gin.Context) {
	var in struct {
		Password string `json:"password"`
	}
	if rootStays(c) {
		return
	}
	if c.ShouldBindJSON(&in) != nil || !passwordIs(c, in.Password) {
		if !c.IsAborted() {
			fail(c, 400, "Enter your password")
		}
		return
	}
	a.mailCode(c, "delete", actor(c).Email)
}

// deleteAccount is step two: the password again and the emailed code. The account locks now and goes on the
// day the lock-in ends.
func (a *App) deleteAccount(c *gin.Context) {
	var in struct {
		Password string `json:"password"`
		Code     string `json:"code"`
	}
	if rootStays(c) {
		return
	}
	if c.ShouldBindJSON(&in) != nil || !passwordIs(c, in.Password) {
		if !c.IsAborted() {
			fail(c, 400, "Enter your password and the emailed code")
		}
		return
	}
	ctx, u := c.Request.Context(), actor(c)
	if err := a.checkOTP(ctx, "delete", u.Email, in.Code); err != nil {
		operationError(c, err)
		return
	}
	at := time.Now().UTC().Add(deleteLockIn).Truncate(time.Millisecond)
	owner := u.Role == "owner"
	what := "their account"
	if owner {
		what = "their account and the business with all its data"
	}
	if owner && len(u.Firms) > 0 {
		what = "their account and its businesses (every firm) with all their data"
	}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, "tid": u.TenantID}, bson.M{"$set": bson.M{"del_at": at}}); e != nil {
			return e
		}
		// An owner's firms go with the account (see firms.go).
		if owner {
			if _, e := a.db.Collection("companies").UpdateMany(ctx, bson.M{"_id": bson.M{"$in": firmIDs(u)}}, bson.M{"$set": bson.M{"del_at": at}}); e != nil {
				return e
			}
		}
		return a.auditChange(ctx, c, "asked to delete account", "users", u.ID, u.Name+" asked to delete "+what+" on "+dayLabel(at), map[string]any{"deleteAt": nil}, map[string]any{"deleteAt": at})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	// Every device is signed out: the whole team's when the business is locked.
	ids := []string{u.ID}
	if owner {
		var team []string
		if e := a.db.Collection("users").Distinct(ctx, "_id", bson.M{"tid": bson.M{"$in": firmIDs(u)}}).Decode(&team); e == nil {
			ids = append(team, u.ID)
		}
	}
	for _, id := range ids {
		if e := a.endSessions(ctx, id, ""); e != nil {
			log.Printf("account deletion: could not sign out %s: %v", id, e)
		}
	}
	a.changed(tenant(c), "devices", "")
	when := dayLabel(at)
	a.spawn("delete email", func() {
		body := "You asked to delete " + strings.TrimPrefix(what, "their ") + " on AnnexPrime.\r\n\r\nIt is locked now and will be deleted for good on " + when + ". To keep it, sign in before then and tick Keep my account.\r\n\r\nIf you did not ask for this, sign in with Keep my account and change your password.\r\n"
		if e := a.mail(u.Email, "Your AnnexPrime account will be deleted on "+when, body); e != nil {
			log.Printf("account deletion email to %s failed: %v", u.Email, e)
		}
	})
	ok(c, 200, "Your account is locked and will be deleted on "+when+". To keep it, sign in before then and tick Keep my account.", gin.H{"deleteAt": at})
}

// lockIn answers a sign-in to an account waiting to be deleted. keep stops the deletion, for the person who asked
// (the owner, for a business); anyone else is refused until it goes. It says whether the sign-in goes on.
func (a *App) lockIn(c *gin.Context, u *User, company *Company, keep bool) bool {
	if u.DeleteAt == nil && company.DeleteAt != nil && u.Role != "owner" {
		fail(c, 403, company.Name+" is being deleted on "+dayLabel(*company.DeleteAt)+" and is locked until then. Ask its owner.")
		return false
	}
	at := u.DeleteAt
	if at == nil {
		at = company.DeleteAt
	}
	if at == nil {
		return true
	}
	if !keep {
		fail(c, 423, "This account is locked and will be deleted on "+dayLabel(*at)+". Tick Keep my account to stop that and sign in.")
		return false
	}
	ctx := c.Request.Context()
	c.Set("session", Session{UserID: u.ID, TenantID: u.TenantID})
	c.Set("user", *u)
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, bson.M{"$unset": bson.M{"del_at": ""}}); e != nil {
			return e
		}
		if u.Role == "owner" {
			if _, e := a.db.Collection("companies").UpdateMany(ctx, bson.M{"_id": bson.M{"$in": firmIDs(*u)}}, bson.M{"$unset": bson.M{"del_at": ""}}); e != nil {
				return e
			}
		}
		return a.auditChange(ctx, c, "kept account", "users", u.ID, u.Name+" stopped the deletion of their account", map[string]any{"deleteAt": at}, map[string]any{"deleteAt": nil})
	})
	if err != nil {
		dbError(c, err)
		return false
	}
	u.DeleteAt, company.DeleteAt = nil, nil
	return true
}

// autoDeleteAccounts deletes accounts whose lock-in is over, soon after start and then hourly.
func (a *App) autoDeleteAccounts() {
	time.Sleep(2 * time.Minute)
	for {
		safely("account deletion", a.deleteDueAccounts)
		time.Sleep(time.Hour)
	}
}

func (a *App) deleteDueAccounts() {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Minute)
	defer cancel()
	due := bson.M{"del_at": bson.M{"$lte": time.Now().UTC()}}
	cur, err := a.db.Collection("users").Find(ctx, due)
	if err != nil {
		log.Printf("account deletion: %v", err)
		return
	}
	var users []User
	if err = cur.All(ctx, &users); err != nil {
		log.Printf("account deletion: %v", err)
		return
	}
	for _, u := range users {
		if u.Role == "owner" {
			// The firms first (one already gone is skipped): the owner's own record goes with the registered company, last.
			for _, id := range u.Firms {
				if err = a.deleteCompany(ctx, id); errors.Is(err, mongo.ErrNoDocuments) {
					err = nil
				} else if err != nil {
					break
				}
			}
			if err == nil {
				err = a.deleteCompany(ctx, u.TenantID)
			}
		} else {
			_ = a.endSessions(ctx, u.ID, "")
			_ = a.dropPins(ctx, u.ID, "")
			if _, err = a.db.Collection("users").DeleteOne(ctx, merge(bson.M{"_id": u.ID}, due)); err == nil {
				_, err = a.db.Collection("audit").InsertOne(ctx, Audit{ID: uuid.NewString(), TenantID: u.TenantID, Actor: "Automatic", Action: "deleted account", Entity: "users", RecordID: u.ID, Detail: u.Name + "'s account was deleted, as they asked 15 days before", At: time.Now().UTC()})
				a.changed(u.TenantID, "team", "")
			}
		}
		if err != nil {
			log.Printf("account deletion of %s failed: %v", u.ID, err)
		}
	}
}

// deleteCompany removes a business for good: every document holding its ID in every collection, its uploads
// and its backups. Its email, username and GSTIN are free again.
func (a *App) deleteCompany(ctx context.Context, tid string) error {
	if _, err := uuid.Parse(tid); err != nil {
		return err // never a path outside the company's own folders
	}
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid, "del_at": bson.M{"$lte": time.Now().UTC()}}).Err(); err != nil {
		return err // kept meanwhile
	}
	var team []string
	if err := a.db.Collection("users").Distinct(ctx, "_id", bson.M{"tid": tid}).Decode(&team); err != nil {
		return err
	}
	for _, id := range team {
		_ = a.endSessions(ctx, id, "")
	}
	names, err := a.db.ListCollectionNames(ctx, bson.M{})
	if err != nil {
		return err
	}
	for _, name := range names {
		if name == "companies" {
			continue
		}
		if _, err = a.db.Collection(name).DeleteMany(ctx, bson.M{"tid": tid}); err != nil {
			return err
		}
	}
	if _, err = a.db.Collection("companies").DeleteOne(ctx, bson.M{"_id": tid}); err != nil {
		return err
	}
	for _, dir := range []string{filepath.Join(a.cfg.UploadDir, tid), filepath.Join(a.cfg.BackupDir, tid)} {
		if e := os.RemoveAll(dir); e != nil {
			log.Printf("account deletion: removing %s failed: %v", dir, e)
		}
	}
	log.Printf("account deletion: company %s deleted", tid)
	// Its searchable copy goes too; Qdrant down meanwhile, the next resync removes it.
	a.spawn("search cleanup", func() {
		ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
		defer cancel()
		if err := a.index.dropCompany(ctx, tid); err != nil && !errors.Is(err, errSearchDown) {
			log.Printf("search: removing company %s failed; the next resync does: %v", tid, err)
		}
	})
	return nil
}

// The root account is the main account of the whole server, and there is one in its whole life: the first company
// owner signed up with ROOT_EMAIL. Claiming it writes meta "root" once (its _id makes a second write fail) and sets
// User.Root, which a unique index allows on one user only. The flag stays with that account for good: changing
// ROOT_EMAIL, or the account's own email, gives root to no one else, and the root account cannot be deleted.
// Root alone sees and uses backups and downloads the whole database; everyone else, owners too, never sees them.
func (a *App) isRoot(u User) bool { return u.Root }

// claimRoot runs at start-up and after each sign-up: while no account has ever been root, the owner holding
// ROOT_EMAIL becomes it. It answers the root account's ID, or "" when there is none yet.
func (a *App) claimRoot(ctx context.Context) string {
	meta := a.db.Collection("meta")
	var claim struct {
		User string `bson:"user"`
	}
	err := meta.FindOne(ctx, bson.M{"_id": "root"}).Decode(&claim)
	if err == nil {
		// Claimed before; the flag is put back should a write have stopped half-way.
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": claim.User, "root": bson.M{"$ne": true}}, bson.M{"$set": bson.M{"root": true}}); e != nil {
			log.Printf("root account: %v", e)
		}
		return claim.User
	}
	email := strings.ToLower(strings.TrimSpace(a.cfg.RootEmail))
	if !errors.Is(err, mongo.ErrNoDocuments) || email == "" {
		return ""
	}
	var u User
	if a.db.Collection("users").FindOne(ctx, bson.M{"email": email, "role": "owner"}).Decode(&u) != nil {
		return ""
	}
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e := meta.InsertOne(ctx, bson.M{"_id": "root", "user": u.ID, "email": u.Email, "at": time.Now().UTC()}); e != nil {
			return e
		}
		_, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, bson.M{"$set": bson.M{"root": true}})
		return e
	})
	if err != nil {
		// Another start-up or sign-up claimed it at the same moment; that one stands.
		if mongo.IsDuplicateKeyError(err) {
			return a.claimRoot(ctx)
		}
		log.Printf("root account: %v", err)
		return ""
	}
	log.Printf("root account: %s (%s) is the root account of this server", u.Name, u.Email)
	return u.ID
}

func (a *App) requireRoot(c *gin.Context) bool {
	if !a.isRoot(actor(c)) {
		fail(c, 403, "Only the root account of AnnexPrime can use backups")
		return false
	}
	return true
}

func dumpKey(token string) string { return "annexprime:dump:" + token }

// dumpCode emails the main account a code for the whole-database download.
func (a *App) dumpCode(c *gin.Context) {
	if a.requireRoot(c) {
		a.mailCode(c, "dump", actor(c).Email)
	}
}

// dumpTicket takes the emailed code and hands back a one-time address for the download, good for five
// minutes, so the browser saves the file itself instead of holding it all in the page.
func (a *App) dumpTicket(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	var in struct {
		Code string `json:"code"`
	}
	_ = c.ShouldBindJSON(&in)
	u := actor(c)
	if err := a.checkOTP(c.Request.Context(), "dump", u.Email, in.Code); err != nil {
		operationError(c, err)
		return
	}
	token := randomToken()
	if err := a.redis.Set(c.Request.Context(), dumpKey(token), u.ID, 5*time.Minute).Err(); err != nil {
		fail(c, 503, "The download cannot start right now; try again")
		return
	}
	ok(c, 200, "Download ready", gin.H{"url": "/api/root/dump/" + token})
}

// dumpDatabase streams every collection of the database, every company's, as a zip of JSON lines (MongoDB
// extended JSON, so types survive). Uploaded files stay on disk and are not in it.
func (a *App) dumpDatabase(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	ctx := c.Request.Context()
	if id, err := a.redis.GetDel(ctx, dumpKey(c.Param("token"))).Result(); err != nil || id != actor(c).ID {
		fail(c, 410, "This download has expired; ask for a new code")
		return
	}
	names, err := a.db.ListCollectionNames(ctx, bson.M{})
	if err != nil {
		dbError(c, err)
		return
	}
	u := actor(c)
	if err = a.auditChange(ctx, c, "downloaded database", "users", u.ID, u.Name+" downloaded the whole database", nil, map[string]any{"collections": names}); err != nil {
		dbError(c, err)
		return
	}
	c.Header("Content-Type", "application/zip")
	c.Header("Content-Disposition", `attachment; filename="annexprime-`+a.cfg.Database+`-`+time.Now().Format("2006-01-02-1504")+`.zip"`)
	z := zip.NewWriter(c.Writer)
	defer z.Close()
	for _, name := range names {
		w, e := z.Create(name + ".jsonl")
		if e != nil {
			log.Printf("database download: %v", e)
			return
		}
		cur, e := a.db.Collection(name).Find(ctx, bson.M{})
		if e != nil {
			log.Printf("database download: %s: %v", name, e)
			return
		}
		for cur.Next(ctx) {
			line, e := bson.MarshalExtJSON(cur.Current, true, false)
			if e == nil {
				_, e = w.Write(append(line, '\n'))
			}
			if e != nil {
				log.Printf("database download: %s: %v", name, e)
				cur.Close(ctx)
				return
			}
		}
		cur.Close(ctx)
	}
}
