package app

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"log"
	"strings"
	"time"
	"unicode"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

// Shop accounts (since v1.21). A shopping link takes an order only from someone signed in: with a shop account of the
// shop (made on its site with a name, phone and password), the customer ID the business gave them, or an AnnexOne
// account. Since v1.24 a shop account lives in the shop's own SQLite database (shopdb.go): one per phone number on that
// shop, good on its site only, and it holds the buyer's saved delivery details. Signed in, My account lists every order the account
// placed on any device, with what was paid and what is still due.
//
// The team decides who a shop account is in the books: accepting its first order makes or picks the customer, and its
// later orders carry that customer (match "account") for the team to check.

// Shopper is a shop account of one shop. The bson tags read the accounts MongoDB kept before v1.24 (importShoppers).
type Shopper struct {
	ID         string    `bson:"_id" json:"id"`
	TenantID   string    `bson:"tid" json:"-"`
	Name       string    `bson:"name" json:"name"`
	Phone      string    `bson:"phone" json:"phone"`
	PhoneKey   string    `bson:"ph_k" json:"-"` // the phone's last ten digits, unique in the company
	Email      string    `bson:"email,omitempty" json:"email"`
	PassHash   string    `bson:"pwd_h" json:"-"`
	Buyer      WebBuyer  `bson:"buyer,omitempty" json:"buyer"` // the delivery details saved with the last order
	CustomerID string    `bson:"cus_id,omitempty" json:"-"`    // the customer its first accepted order became
	CreatedAt  time.Time `bson:"c_at" json:"createdAt"`
	LastAt     time.Time `bson:"l_at,omitempty" json:"-"`
}

// shopperPhone is a phone number's last ten digits, the key a shop account is found by.
func shopperPhone(phone string) string {
	d := strings.Map(func(r rune) rune {
		if unicode.IsDigit(r) {
			return r
		}
		return -1
	}, phone)
	if len(d) > 10 {
		d = d[len(d)-10:]
	}
	return d
}

// shopperVisitor is a shop account signed in on its shop: its buyer details are the saved ones, with its name and phone.
func shopperVisitor(s Shopper, link Link) *linkVisitor {
	b := s.Buyer
	b.Name, b.Phone = cmpOr(b.Name, s.Name), cmpOr(b.Phone, s.Phone)
	if b.Email == "" {
		b.Email = s.Email
	}
	v := &linkVisitor{TenantID: link.TenantID, LinkID: link.ID, Way: "shop", ShopperID: s.ID, Name: s.Name, Buyer: b, Phone: s.Phone, Email: s.Email}
	if s.CustomerID != "" {
		v.CustomerID, v.Match = s.CustomerID, "account"
	}
	return v
}

// shopperSignIn checks a shop account's phone (or email) and password. Wrong tries count per account, from any address.
func (a *App) shopperSignIn(c *gin.Context, link Link, login, password string) *linkVisitor {
	ctx := c.Request.Context()
	fails := failKey(c.ClientIP(), link.TenantID+":shop:"+login)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong tries. Try again in 15 minutes.")
		return nil
	}
	db, err := a.shopDB(ctx, link)
	if err != nil {
		log.Printf("opening the database of shop %s failed: %v", link.ID, err)
		fail(c, 503, "Cannot sign in right now; try again")
		return nil
	}
	s, err := findShopper(ctx, db, login)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		log.Printf("reading an account of shop %s failed: %v", link.ID, err)
		fail(c, 503, "Cannot sign in right now; try again")
		return nil
	}
	hash := cmpOr(s.PassHash, dummyHash)
	if bcrypt.CompareHashAndPassword([]byte(hash), []byte(password)) != nil || err != nil {
		a.countFail(ctx, fails)
		fail(c, 401, "Phone, email or password is incorrect")
		return nil
	}
	_ = a.redis.Del(ctx, fails).Err()
	_ = updateShopper(ctx, db, s.ID, "last_at = ?", time.Now().UnixMilli())
	return shopperVisitor(s, link)
}

// shopperSignUp: POST /api/public/links/:token/sign-up {name, phone, email, password}, a new shop account of the
// business, signed in at once.
func (a *App) shopperSignUp(c *gin.Context) {
	link := c.MustGet("link").(Link)
	if link.Type != "shop" {
		fail(c, 404, "This link does not take orders")
		return
	}
	var in struct {
		Name     string `json:"name"`
		Phone    string `json:"phone"`
		Email    string `json:"email"`
		Password string `json:"password"`
	}
	if c.ShouldBindJSON(&in) != nil {
		fail(c, 400, "Enter your name, phone and a password")
		return
	}
	buyer, words := cleanBuyer(WebBuyer{Name: in.Name, Phone: in.Phone, Email: in.Email})
	switch {
	case words != "":
		fail(c, 400, words)
		return
	case len(shopperPhone(buyer.Phone)) < 7:
		fail(c, 400, "Enter a valid phone number")
		return
	case !validPassword(in.Password):
		fail(c, 400, "A password is 8 to 72 characters")
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), bcrypt.DefaultCost)
	if err != nil {
		fail(c, 500, "Could not make the account")
		return
	}
	ctx, now := c.Request.Context(), time.Now().UTC().Truncate(time.Millisecond)
	s := Shopper{ID: uuid.NewString(), TenantID: link.TenantID, Name: buyer.Name, Phone: buyer.Phone, PhoneKey: shopperPhone(buyer.Phone), Email: buyer.Email, PassHash: string(hash), Buyer: buyer, CreatedAt: now, LastAt: now}
	db, err := a.shopDB(ctx, link)
	if err == nil {
		err = insertShopper(ctx, db, s, false)
	}
	if errors.Is(err, errShopperTaken) {
		fail(c, 409, "An account with this phone or email is already here. Sign in instead.")
		return
	}
	if err != nil {
		log.Printf("making an account on shop %s failed: %v", link.ID, err)
		fail(c, 503, "Could not make the account; try again")
		return
	}
	a.visitorAudit(c, link.TenantID, s.Name, "made shop account", "links", link.ID, s.Name+" ("+s.Phone+") made an account on "+link.Name)
	a.startLinkSession(c, shopperVisitor(s, link), "Welcome, "+s.Name+". Your account is ready.")
}

// saveShopperBuyer keeps the delivery details of a signed-in buyer's order for their next one: on a shop account, and in
// the session of any sign-in.
func (a *App) saveShopperBuyer(c *gin.Context, v *linkVisitor, b WebBuyer) {
	ctx := c.Request.Context()
	if v.Way == "shop" && v.ShopperID != "" {
		data, _ := json.Marshal(b)
		db, err := a.openShopDB(ctx, v.LinkID, v.TenantID)
		if err == nil {
			err = updateShopper(ctx, db, v.ShopperID, "buyer = ?, last_at = ?", string(data), time.Now().UnixMilli())
		}
		if err != nil {
			log.Printf("shop account %s: saving the delivery details failed: %v", v.ShopperID, err)
		}
	}
	v.Buyer = b
	token, err := c.Cookie(linkCookie)
	if err != nil || len(token) != 64 {
		return
	}
	if data, e := json.Marshal(v); e == nil {
		_ = a.redis.SetArgs(ctx, linkSessionKey(token), data, redis.SetArgs{KeepTTL: true}).Err()
	}
}

// shopperAccepted remembers the customer a shop account's accepted order became, for its later orders.
func (a *App) shopperAccepted(ctx context.Context, w WebOrder) {
	if w.ShopperID == "" || w.CustomerID == "" {
		return
	}
	db, err := a.openShopDB(ctx, w.LinkID, w.TenantID)
	if err == nil {
		err = updateShopper(ctx, db, w.ShopperID, "customer_id = ?", w.CustomerID)
	}
	if err != nil {
		log.Printf("shop account %s: remembering its customer failed: %v", w.ShopperID, err)
	}
}

// webPaid is what has been paid of a web order: online at checkout, and the payment links made for it that were paid.
func (a *App) webPaid(ctx context.Context, rows []WebOrder) map[string]int64 {
	paid, ids := map[string]int64{}, []string{}
	for _, w := range rows {
		ids = append(ids, w.ID)
		if w.Pay != nil && w.Pay.State == "paid" {
			paid[w.ID] += w.Pay.AmountPaise
		}
	}
	if len(ids) == 0 {
		return paid
	}
	var asks []PayLink
	if cur, err := a.db.Collection("pay_links").Find(ctx, bson.M{"web_id": bson.M{"$in": ids}, "st": "paid"}, options.Find().SetProjection(bson.M{"web_id": 1, "amt": 1, "st": 1})); err == nil && cur.All(ctx, &asks) == nil {
		for _, l := range asks {
			paid[l.WebOrderID] += l.AmountPaise
		}
	}
	return paid
}

// shopSummary adds up a buyer's orders: how many, their total, what was paid and what is still due on the live ones.
func shopSummary(rows []gin.H) gin.H {
	var n, live, total, paid, due int64
	for _, r := range rows {
		n++
		st, _ := r["status"].(string)
		if st == "rejected" || st == "cancelled" || st == "expired" {
			continue
		}
		live++
		t, _ := r["totalPaise"].(int64)
		p, _ := r["paidPaise"].(int64)
		total, paid = total+t, paid+p
		if t > p && st != "unpaid" {
			due += t - p
		}
	}
	return gin.H{"orders": n, "live": live, "totalPaise": total, "paidPaise": paid, "duePaise": due}
}

// shopperView is what My account shows of the signed-in visitor.
func shopperView(v *linkVisitor) gin.H {
	if v == nil {
		return nil
	}
	return gin.H{"way": v.Way, "name": v.Name, "phone": v.Phone, "email": v.Email, "match": v.Match, "buyer": v.Buyer}
}
