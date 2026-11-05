package app

import (
	"context"
	"encoding/json"
	"fmt"
	"regexp"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Firms: one owner's account runs up to maxFirms businesses, each a company of its own with its own GSTIN,
// business details, logo, settings, team and books (Shreeji Silver, Annex Enterprise). The first is the company
// the owner registered (User.TenantID); the others are listed on the owner (User.Firms) and name their owner
// (Company.Owner). The account's sign-in, password, devices and username stay one. A session works in one firm
// at a time (Session.TenantID); switching changes only that, so every tab of the browser follows, and a tab still
// showing the firm it left is turned back by the X-Firm check in authenticate.
const maxFirms = 5

// Firm is one of an account's firms as the account menu lists it.
type Firm struct {
	ID    string `json:"id"`
	Name  string `json:"name"`
	GSTIN string `json:"gstin"`
	City  string `json:"city"`
	Main  bool   `json:"main"` // the company the account registered
}

// firmIDs is every company the account runs, the registered one first.
func firmIDs(u User) []string { return append([]string{u.TenantID}, u.Firms...) }

// firmList is the account's firms for the menu: an owner's, in order; a team member works in one company and has none.
func (a *App) firmList(ctx context.Context, u User) []Firm {
	out := []Firm{}
	if u.Role != "owner" {
		return out
	}
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": firmIDs(u)}}, options.Find().SetProjection(bson.M{"name": 1, "gstin": 1, "city": 1}))
	if err != nil {
		return out
	}
	var rows []Company
	if cur.All(ctx, &rows) != nil {
		return out
	}
	for _, id := range firmIDs(u) {
		if i := slices.IndexFunc(rows, func(c Company) bool { return c.ID == id }); i >= 0 {
			out = append(out, Firm{ID: id, Name: rows[i].Name, GSTIN: rows[i].GSTIN, City: rows[i].City, Main: id == u.TenantID})
		}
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
	firms := a.firmList(c.Request.Context(), actor(c))
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d firms", len(firms)), "data": firms})
}

// createFirm: POST /firms, another company registered on the owner's account from Settings → Companies, with its
// own business details. It starts with the default settings and no records; the owner switches to it from the sidebar.
func (a *App) createFirm(c *gin.Context) {
	u := actor(c)
	if u.Role != "owner" {
		fail(c, 403, "Only the owner of the account can register another company")
		return
	}
	var in Company
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid company details", err)
		return
	}
	firm, msg := cleanCompany(Company{Name: in.Name, BusinessType: in.BusinessType, Email: in.Email, Phone: in.Phone, Address: in.Address, City: in.City, State: in.State, Pincode: in.Pincode, GSTIN: in.GSTIN, PAN: in.PAN})
	if msg != "" {
		fail(c, 400, msg)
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
	firm.ID, firm.Slug, firm.Currency, firm.CreatedAt, firm.Owner = uuid.NewString(), slug, "INR", time.Now().UTC(), u.ID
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
	// Invoices other businesses made toward its GSTIN wait for it, as for a newly registered company.
	a.claimed(ctx, firm)
	ok(c, 201, firm.Name+" registered. Switch to it from the sidebar to set it up.", firm)
}

// switchFirm: POST /firms/:id/switch, the session works in another of the account's firms from now on.
func (a *App) switchFirm(c *gin.Context) {
	u := actor(c)
	id := c.Param("id")
	if u.Role != "owner" || !slices.Contains(firmIDs(u), id) {
		fail(c, 404, "This company is not on your account")
		return
	}
	ctx := c.Request.Context()
	var company Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": id}).Decode(&company); err != nil {
		dbError(c, err)
		return
	}
	s := c.MustGet("session").(Session)
	s.TenantID = id
	data, err := json.Marshal(s)
	if err == nil {
		err = a.redis.SetArgs(ctx, c.GetString("sessionKey"), data, redis.SetArgs{KeepTTL: true, Mode: "XX"}).Err()
	}
	if err != nil {
		fail(c, 503, "Could not switch company; try again")
		return
	}
	c.Set("session", s)
	if err = a.auditChange(ctx, c, "switched firm", "companies", id, u.Name+" started working in "+company.Name, nil, map[string]any{"companyId": id}); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": "Working in " + company.Name, "user": u, "company": company, "csrfToken": s.CSRF, "root": a.isRoot(u), "firms": a.firmList(ctx, u)})
}
