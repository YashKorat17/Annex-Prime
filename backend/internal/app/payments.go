package app

import (
	"bytes"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"math/big"
	"net/http"
	"net/url"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Payments through PhonePe, and paid straight to a bank account.
//
//   - Payment links (Links → Payment links): a business asks a customer for an amount. The link is AnnexOne's own page,
//     /pay/<token>, and pays straight into the business's bank account or UPI ID (Settings → Business), which it must
//     give first: its UPI QR code and bank details, and a form for the customer to send the reference (UTR) of what they
//     paid. While AnnexOne's PhonePe gateway is on, the page also takes UPI, cards and net banking on PhonePe (Standard
//     Checkout, on AnnexOne's one merchant account: no business has a Client ID of its own), the link turns Paid by
//     itself, and the payment is split in AnnexOne's books for the business (splits.go).
//   - Plans: an account owner buys a plan on the Plans page with root's PhonePe gateway (master console → Plans →
//     Payments; PhonePe Standard Checkout, checkout/v2), or by bank transfer to root's account, which root approves.
//     A paid plan becomes the account's subscription at once, added on after the days left of the same plan.
//
// Nothing PhonePe says is taken on its word: a webhook (/api/public/phonepe/<company or root>) only makes the API ask
// PhonePe's status API for that order, as the pages do when someone comes back from paying. A gateway's Client Secret is
// sealed (AES-256-GCM under the server key, MPIN_KEY) and never sent back.

// PayGateway is a PhonePe merchant's credentials, a company's (ID: its tid) or root's (ID "root", which also holds the
// bank account and UPI ID plans may be paid to directly).
type PayGateway struct {
	ID       string `bson:"_id" json:"-"`
	ClientID string `bson:"cid,omitempty" json:"clientId"`
	Secret   []byte `bson:"sec,omitempty" json:"-"`
	Version  string `bson:"ver,omitempty" json:"clientVersion"`
	Live     bool   `bson:"live,omitempty" json:"live"` // production; false: PhonePe's sandbox (UAT)
	// Root only: AnnexOne's fee on each business's online payment, in hundredths of a percent (splits.go).
	FeeBps    int64        `bson:"fee,omitempty" json:"feeBps"`
	Bank      *BankDetails `bson:"bank,omitempty" json:"bank,omitempty"`
	UPI       string       `bson:"upi,omitempty" json:"upi,omitempty"`
	By        string       `bson:"by,omitempty" json:"updatedBy,omitempty"`
	UpdatedAt time.Time    `bson:"u_at,omitempty" json:"updatedAt,omitzero"`
	// Set: a Client Secret is stored (it is never sent).
	Set bool `bson:"-" json:"set"`
}

// PayLink is one payment link: an amount a business asks of someone, paid on its page /pay/<Token>.
// Status: open, claimed (the payer sent a reference of a direct payment, waiting for the business), paid or cancelled;
// an open link past ExpiresAt is expired.
type PayLink struct {
	ID          string    `bson:"_id" json:"id"`
	TenantID    string    `bson:"tid" json:"-"`
	Token       string    `bson:"tok" json:"token"`
	Code        string    `bson:"code" json:"code"`
	Order       string    `bson:"ord" json:"-"` // PhonePe's merchantOrderId
	AmountPaise int64     `bson:"amt" json:"amountPaise"`
	Purpose     string    `bson:"purp,omitempty" json:"purpose"`
	CustomerID  string    `bson:"cus_id,omitempty" json:"customerId,omitempty"`
	Name        string    `bson:"name,omitempty" json:"name"`
	Phone       string    `bson:"phone,omitempty" json:"phone,omitempty"`
	Email       string    `bson:"email,omitempty" json:"email,omitempty"`
	ExpiresAt   time.Time `bson:"exp" json:"expiresAt"`
	Status      string    `bson:"st" json:"status"`
	// Gateway: the link takes PhonePe through AnnexOne's gateway; each try is a checkout order of its own (Orders,
	// newest last, the first being Order), its page kept a while in URL. PhonePeURL is a link made on a business's own
	// PhonePe before v1.20, no longer used.
	Gateway    bool      `bson:"gw,omitempty" json:"gateway"`
	Orders     []string  `bson:"ords,omitempty" json:"-"`
	URL        string    `bson:"url,omitempty" json:"-"`
	TriedAt    time.Time `bson:"t_at,omitempty" json:"-"`
	PhonePeURL string    `bson:"pp_url,omitempty" json:"-"`
	// WebOrderID: the shopping link's order this link asks payment for; its tracking page shows it.
	WebOrderID string    `bson:"web_id,omitempty" json:"webOrderId,omitempty"`
	Paid       *PaidBy   `bson:"paid,omitempty" json:"paid,omitempty"`
	Claim      *PayClaim `bson:"claim,omitempty" json:"claim,omitempty"`
	By         string    `bson:"by,omitempty" json:"-"`
	ByName     string    `bson:"by_n,omitempty" json:"byName"`
	CheckedAt  time.Time `bson:"chk,omitempty" json:"-"`
	CreatedAt  time.Time `bson:"c_at" json:"createdAt"`
	UpdatedAt  time.Time `bson:"u_at" json:"updatedAt"`
}

// PaidBy says how a link or plan was paid: phonepe, or directly by upi, bank or cash (marked by the business or root).
type PaidBy struct {
	At     time.Time `bson:"at" json:"at"`
	Method string    `bson:"m" json:"method"`
	Ref    string    `bson:"ref,omitempty" json:"ref,omitempty"`
	Mode   string    `bson:"mode,omitempty" json:"mode,omitempty"` // PhonePe's payment mode: UPI_INTENT, CARD, NET_BANKING…
	By     string    `bson:"by,omitempty" json:"by,omitempty"`
}

// PayClaim is what a payer says they paid directly: the reference (UTR) and their name.
type PayClaim struct {
	At   time.Time `bson:"at" json:"at"`
	Ref  string    `bson:"ref" json:"ref"`
	Name string    `bson:"name,omitempty" json:"name,omitempty"`
	Note string    `bson:"note,omitempty" json:"note,omitempty"`
}

// PlanOrder is an account owner buying a plan: State pending (on PhonePe), claimed (paid by bank transfer, waiting for
// root), paid, failed or rejected.
type PlanOrder struct {
	ID          string     `bson:"_id" json:"id"` // PhonePe's merchantOrderId too
	Owner       string     `bson:"own" json:"-"`
	TenantID    string     `bson:"tid" json:"-"`
	Company     string     `bson:"co_n,omitempty" json:"company,omitempty"`
	OwnerName   string     `bson:"own_n,omitempty" json:"ownerName,omitempty"`
	PlanID      string     `bson:"plan" json:"planId"`
	PlanName    string     `bson:"plan_n" json:"planName"`
	AmountPaise int64      `bson:"amt" json:"amountPaise"`
	Days        int        `bson:"days,omitempty" json:"days"`
	Method      string     `bson:"m" json:"method"` // phonepe or bank
	State       string     `bson:"st" json:"state"`
	Ref         string     `bson:"ref,omitempty" json:"ref,omitempty"`
	Reason      string     `bson:"why,omitempty" json:"reason,omitempty"`
	Paid        *PaidBy    `bson:"paid,omitempty" json:"paid,omitempty"`
	EndsAt      *time.Time `bson:"to,omitempty" json:"endsAt,omitempty"` // the subscription's end it gave
	CreatedAt   time.Time  `bson:"c_at" json:"createdAt"`
	UpdatedAt   time.Time  `bson:"u_at" json:"updatedAt"`
}

// ----- PhonePe -----

// phonePe is one merchant's credentials, as PhonePe's APIs take them.
type phonePe struct {
	ClientID, Secret, Version string
	Live                      bool
}

// hosts are PhonePe's authorization and API addresses: production, or the sandbox for both.
func (p phonePe) hosts() (string, string) {
	if p.Live {
		return "https://api.phonepe.com/apis/identity-manager", "https://api.phonepe.com/apis/pg"
	}
	return "https://api-preprod.phonepe.com/apis/pg-sandbox", "https://api-preprod.phonepe.com/apis/pg-sandbox"
}

var (
	phonePeHTTP   = &http.Client{Timeout: 8 * time.Second} // under the API's own 12 seconds a request
	phonePeTokens = struct {
		sync.Mutex
		m map[string]phonePeToken
	}{m: map[string]phonePeToken{}}
)

type phonePeToken struct {
	token string
	until time.Time
}

func (p phonePe) key() string {
	sum := sha256.Sum256([]byte(fmt.Sprint(p.ClientID, "\x00", p.Secret, "\x00", p.Version, "\x00", p.Live)))
	return hex.EncodeToString(sum[:])
}

// phonePeError is PhonePe's answer to a call that did not work, in words for the person.
func phonePeError(status int, body []byte) error {
	var e struct {
		Code    string `json:"code"`
		Message string `json:"message"`
	}
	_ = json.Unmarshal(body, &e)
	switch {
	case status == 401 || e.Code == "401":
		return businessError("PhonePe did not accept the Client ID, Client Secret and Client Version; check them, and that Sandbox or Live matches them")
	case e.Message != "":
		return businessError("PhonePe: " + shortText(e.Message, 200))
	}
	return businessError(fmt.Sprintf("PhonePe answered %d; try again in a moment", status))
}

// token is an O-Bearer token for p, kept until a minute before it ends.
func (p phonePe) token(ctx context.Context) (string, error) {
	key := p.key()
	phonePeTokens.Lock()
	t, found := phonePeTokens.m[key]
	phonePeTokens.Unlock()
	if found && time.Now().Add(time.Minute).Before(t.until) {
		return t.token, nil
	}
	auth, _ := p.hosts()
	form := url.Values{"client_id": {p.ClientID}, "client_version": {p.Version}, "client_secret": {p.Secret}, "grant_type": {"client_credentials"}}
	req, err := http.NewRequestWithContext(ctx, "POST", auth+"/v1/oauth/token", strings.NewReader(form.Encode()))
	if err != nil {
		return "", err
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	res, err := phonePeHTTP.Do(req)
	if err != nil {
		return "", businessError("PhonePe could not be reached; try again in a moment")
	}
	defer res.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(res.Body, 1<<20))
	if res.StatusCode/100 != 2 {
		return "", phonePeError(res.StatusCode, body)
	}
	var out struct {
		Token     string `json:"access_token"`
		ExpiresAt int64  `json:"expires_at"`
	}
	if json.Unmarshal(body, &out) != nil || out.Token == "" {
		return "", businessError("PhonePe gave no token; check the credentials")
	}
	until := time.Unix(out.ExpiresAt, 0)
	if out.ExpiresAt == 0 || until.Before(time.Now()) {
		until = time.Now().Add(10 * time.Minute)
	}
	phonePeTokens.Lock()
	phonePeTokens.m[key] = phonePeToken{out.Token, until}
	phonePeTokens.Unlock()
	return out.Token, nil
}

// call sends one JSON call to PhonePe's API (path from /checkout or /paylinks) and reads its answer into out.
func (p phonePe) call(ctx context.Context, method, path string, in, out any) error {
	for try := 0; try < 2; try++ {
		tok, err := p.token(ctx)
		if err != nil {
			return err
		}
		var body io.Reader
		if in != nil {
			raw, err := json.Marshal(in)
			if err != nil {
				return err
			}
			body = bytes.NewReader(raw)
		}
		_, api := p.hosts()
		req, err := http.NewRequestWithContext(ctx, method, api+path, body)
		if err != nil {
			return err
		}
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Authorization", "O-Bearer "+tok)
		res, err := phonePeHTTP.Do(req)
		if err != nil {
			return businessError("PhonePe could not be reached; try again in a moment")
		}
		raw, _ := io.ReadAll(io.LimitReader(res.Body, 1<<20))
		res.Body.Close()
		// A token PhonePe ended early: forget it and ask for a new one, once.
		if res.StatusCode == 401 && try == 0 {
			phonePeTokens.Lock()
			delete(phonePeTokens.m, p.key())
			phonePeTokens.Unlock()
			continue
		}
		if res.StatusCode/100 != 2 {
			return phonePeError(res.StatusCode, raw)
		}
		if out != nil && json.Unmarshal(raw, out) != nil {
			return businessError("PhonePe's answer could not be read")
		}
		return nil
	}
	return businessError("PhonePe did not accept the credentials")
}

// phonePeStatus is what PhonePe's status APIs say of an order or payment link.
type phonePeStatus struct {
	State          string `json:"state"`
	PaymentDetails []struct {
		PaymentMode   string `json:"paymentMode"`
		TransactionID string `json:"transactionId"`
		State         string `json:"state"`
		Timestamp     int64  `json:"timestamp"`
	} `json:"paymentDetails"`
}

// completed is the payment that completed the order: its time, transaction ID and mode.
func (s phonePeStatus) completed() PaidBy {
	paid := PaidBy{At: time.Now().UTC().Truncate(time.Millisecond), Method: "phonepe"}
	for _, d := range s.PaymentDetails {
		if d.State == "COMPLETED" {
			paid.Ref, paid.Mode = shortText(d.TransactionID, 80), shortText(d.PaymentMode, 30)
			if d.Timestamp > 0 {
				paid.At = time.UnixMilli(d.Timestamp).UTC()
			}
		}
	}
	return paid
}

// ----- gateways, sealed -----

func (a *App) payAEAD() (cipher.AEAD, error) {
	mac := hmac.New(sha256.New, a.pinSecret)
	mac.Write([]byte("annexprime payment gateway v1"))
	block, err := aes.NewCipher(mac.Sum(nil))
	if err != nil {
		return nil, err
	}
	return cipher.NewGCM(block)
}

func (a *App) sealSecret(id, secret string) ([]byte, error) {
	g, err := a.payAEAD()
	if err != nil {
		return nil, err
	}
	nonce := make([]byte, g.NonceSize())
	if _, err = rand.Read(nonce); err != nil {
		return nil, err
	}
	return g.Seal(nonce, nonce, []byte(secret), []byte(id)), nil
}

func (a *App) openSecret(id string, sealed []byte) string {
	g, err := a.payAEAD()
	if err != nil || len(sealed) < g.NonceSize() {
		return ""
	}
	plain, err := g.Open(nil, sealed[:g.NonceSize()], sealed[g.NonceSize():], []byte(id))
	if err != nil {
		log.Printf("payments: the gateway secret of %s does not open: %v", id, err)
		return ""
	}
	return string(plain)
}

// gateway is the stored gateway of id (a company's tid, or "root"); a blank one when there is none.
func (a *App) gateway(ctx context.Context, id string) (PayGateway, error) {
	var g PayGateway
	err := a.db.Collection("pay_gateways").FindOne(ctx, bson.M{"_id": id}).Decode(&g)
	if errors.Is(err, mongo.ErrNoDocuments) {
		return PayGateway{ID: id}, nil
	}
	g.Set = len(g.Secret) > 0 && g.ClientID != ""
	return g, err
}

// phonePeOf is id's PhonePe credentials, or false when it has none.
func (a *App) phonePeOf(ctx context.Context, id string) (phonePe, bool, error) {
	g, err := a.gateway(ctx, id)
	if err != nil || !g.Set {
		return phonePe{}, false, err
	}
	secret := a.openSecret(id, g.Secret)
	if secret == "" {
		return phonePe{}, false, nil
	}
	return phonePe{ClientID: g.ClientID, Secret: secret, Version: cmpOr(g.Version, "1"), Live: g.Live}, true, nil
}

var (
	clientIDWord = regexp.MustCompile(`^[A-Za-z0-9_.-]{4,100}$`)
	versionWord  = regexp.MustCompile(`^[0-9]{1,6}$`)
	upiWord      = regexp.MustCompile(`^[a-zA-Z0-9._-]{2,64}@[a-zA-Z0-9.]{2,64}$`)
	accountWord  = regexp.MustCompile(`^[0-9]{6,20}$`)
	ifscWord     = regexp.MustCompile(`^[A-Z]{4}0[A-Z0-9]{6}$`)
	refWord      = regexp.MustCompile(`^[A-Za-z0-9 /_-]{6,40}$`)
)

// gatewayInput is a gateway as Settings → Payments or the master console sends it; a blank secret keeps the stored one.
type gatewayInput struct {
	ClientID string       `json:"clientId"`
	Secret   string       `json:"clientSecret"`
	Version  string       `json:"clientVersion"`
	Live     bool         `json:"live"`
	Bank     *BankDetails `json:"bank"`
	UPI      *string      `json:"upi"`
	FeeBps   *int64       `json:"feeBps"`
}

// saveGateway checks a gateway (a token from PhonePe proves the credentials) and stores it under id.
func (a *App) saveGateway(c *gin.Context, id string, withBank bool) {
	var in gatewayInput
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid payment settings", err)
		return
	}
	ctx := c.Request.Context()
	old, err := a.gateway(ctx, id)
	if err != nil {
		dbError(c, err)
		return
	}
	in.ClientID, in.Secret, in.Version = strings.TrimSpace(in.ClientID), strings.TrimSpace(in.Secret), cmpOr(strings.TrimSpace(in.Version), "1")
	set := bson.M{"by": actor(c).Name, "u_at": time.Now().UTC().Truncate(time.Millisecond)}
	unset := bson.M{}
	if in.ClientID == "" {
		unset["cid"], unset["sec"], unset["ver"], unset["live"] = "", "", "", ""
	} else {
		if !clientIDWord.MatchString(in.ClientID) || !versionWord.MatchString(in.Version) || len(in.Secret) > 200 {
			fail(c, 400, "Enter the Client ID, Client Secret and Client Version from PhonePe's dashboard (Developer Settings)")
			return
		}
		secret := in.Secret
		if secret == "" && old.ClientID == in.ClientID {
			secret = a.openSecret(id, old.Secret)
		}
		if secret == "" {
			fail(c, 400, "Enter the Client Secret")
			return
		}
		if _, err := (phonePe{ClientID: in.ClientID, Secret: secret, Version: in.Version, Live: in.Live}).token(ctx); err != nil {
			operationError(c, err)
			return
		}
		sealed, err := a.sealSecret(id, secret)
		if err != nil {
			dbError(c, err)
			return
		}
		set["cid"], set["sec"], set["ver"], set["live"] = in.ClientID, sealed, in.Version, in.Live
	}
	if withBank {
		if in.Bank != nil {
			b := BankDetails{Name: shortText(in.Bank.Name, 80), Holder: shortText(in.Bank.Holder, 100), Account: strings.ReplaceAll(in.Bank.Account, " ", ""), IFSC: strings.ToUpper(strings.TrimSpace(in.Bank.IFSC)), Branch: shortText(in.Bank.Branch, 80)}
			if (b.Account != "" && !accountWord.MatchString(b.Account)) || (b.IFSC != "" && !ifscWord.MatchString(b.IFSC)) || (b.Account == "") != (b.IFSC == "") {
				fail(c, 400, "A bank account is its number (6–20 digits) with its IFSC (like SBIN0001234)")
				return
			}
			if b.Account == "" {
				unset["bank"] = ""
			} else {
				set["bank"] = b
			}
		}
		if in.FeeBps != nil {
			if *in.FeeBps < 0 || *in.FeeBps > maxFeeBps {
				fail(c, 400, "AnnexOne's fee is 0–10% of a payment")
				return
			}
			set["fee"] = *in.FeeBps
		}
		if in.UPI != nil {
			if v := strings.TrimSpace(*in.UPI); v == "" {
				unset["upi"] = ""
			} else if !upiWord.MatchString(v) {
				fail(c, 400, "Enter a UPI ID like shop@okaxis, or leave it blank")
				return
			} else {
				set["upi"] = v
			}
		}
	}
	update := bson.M{"$set": set}
	if len(unset) > 0 {
		update["$unset"] = unset
	}
	if _, err := a.db.Collection("pay_gateways").UpdateOne(ctx, bson.M{"_id": id}, update, options.UpdateOne().SetUpsert(true)); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "changed payment settings", "pay_gateways", id, cmpOr(in.ClientID, "PhonePe removed"), nil, nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	g, _ := a.gateway(ctx, id)
	words := "Payment settings saved"
	if g.Set {
		words = "PhonePe is connected (" + map[bool]string{true: "live", false: "sandbox"}[g.Live] + ")"
	}
	ok(c, 200, words, g)
}

// ----- payment links -----

const payAlphabet = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"

func randomWord(n int, alphabet string) string {
	out := make([]byte, n)
	for i := range out {
		v, err := rand.Int(rand.Reader, big.NewInt(int64(len(alphabet))))
		if err != nil {
			panic(err)
		}
		out[i] = alphabet[v.Int64()]
	}
	return string(out)
}

// shown is a link as its business reads it: expired when open past its end.
func (l PayLink) shown() PayLink {
	if (l.Status == "open" || l.Status == "claimed") && time.Now().After(l.ExpiresAt) && l.Paid == nil {
		l.Status = "expired"
	}
	return l
}

// directTo is where a company is paid directly: false when it has neither a bank account nor a UPI ID.
func directTo(co Company) bool {
	return co.UPI != "" || (co.Bank != nil && co.Bank.Account != "" && co.Bank.IFSC != "")
}

// listPayLinks: GET /api/paylinks, the newest 300.
func (a *App) listPayLinks(c *gin.Context) {
	ctx := c.Request.Context()
	links := []PayLink{}
	cur, err := a.db.Collection("pay_links").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(300))
	if err == nil {
		err = cur.All(ctx, &links)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	for i := range links {
		links[i] = links[i].shown()
	}
	ok(c, 200, fmt.Sprintf("%d payment links", len(links)), links)
}

// createPayLink: POST /api/paylinks {amountPaise, purpose, customerId, name, phone, email, days, webOrderId}. With a web
// order, the buyer's name and phone fill in, and the order's tracking page shows the link.
func (a *App) createPayLink(c *gin.Context) {
	var in struct {
		AmountPaise int64  `json:"amountPaise"`
		Purpose     string `json:"purpose"`
		CustomerID  string `json:"customerId"`
		Name        string `json:"name"`
		Phone       string `json:"phone"`
		Email       string `json:"email"`
		Days        int    `json:"days"`
		WebOrderID  string `json:"webOrderId"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid payment link", err)
		return
	}
	in.Purpose, in.Name, in.Email = shortText(in.Purpose, 200), shortText(in.Name, 100), strings.ToLower(strings.TrimSpace(in.Email))
	in.Phone = phoneDigits(in.Phone)
	switch {
	case in.AmountPaise < 100 || in.AmountPaise > 10_00_000_00:
		fail(c, 400, "Ask for ₹1 to ₹10,00,000")
		return
	case in.Days < 1 || in.Days > 30:
		fail(c, 400, "A payment link stays open for 1 to 30 days")
		return
	case in.Phone != "" && len(in.Phone) != 10:
		fail(c, 400, "A phone number is 10 digits")
		return
	case in.Email != "" && !strings.Contains(in.Email, "@"):
		fail(c, 400, "Enter a valid email, or leave it blank")
		return
	}
	ctx := c.Request.Context()
	var co Company
	if err := a.readCompany(ctx, tenant(c), &co); err != nil {
		dbError(c, err)
		return
	}
	if !directTo(co) {
		fail(c, 409, "First add the bank account or UPI ID payments go to, in Settings → Business")
		return
	}
	if in.WebOrderID != "" {
		var w WebOrder
		if err := a.db.Collection("web_orders").FindOne(ctx, bson.M{"_id": in.WebOrderID, "tid": tenant(c)}).Decode(&w); err != nil {
			fail(c, 400, "Choose a web order of this company")
			return
		}
		if w.Status == "rejected" || w.Status == "unpaid" {
			fail(c, 409, "Order "+w.Code+" is "+w.Status)
			return
		}
		in.CustomerID = cmpOr(in.CustomerID, w.CustomerID)
		in.Name, in.Email, in.Purpose = cmpOr(in.Name, w.Buyer.Name), cmpOr(in.Email, w.Buyer.Email), cmpOr(in.Purpose, "Order "+w.Code)
		if in.Phone == "" {
			in.Phone = phoneDigits(w.Buyer.Phone)
		}
	}
	if in.CustomerID != "" {
		cus, err := a.getRecord(ctx, tenant(c), "customers", in.CustomerID)
		if err != nil {
			fail(c, 400, "Choose a customer of this company")
			return
		}
		in.Name = cmpOr(in.Name, cus.Name)
		if in.Phone == "" && len(cus.Phones) > 0 {
			in.Phone = strings.TrimPrefix(strings.ReplaceAll(cus.Phones[0], " ", ""), "+91")
		}
		if in.Email == "" {
			in.Email = cus.Email
		}
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	u := actor(c)
	l := PayLink{ID: uuid.NewString(), TenantID: tenant(c), Token: randomWord(22, payAlphabet+"abcdefghijkmnopqrstuvwxyz"), Code: "PAY-" + randomWord(6, payAlphabet), Order: "AOL" + randomWord(20, payAlphabet),
		AmountPaise: in.AmountPaise, Purpose: in.Purpose, CustomerID: in.CustomerID, Name: in.Name, Phone: in.Phone, Email: in.Email,
		ExpiresAt: now.AddDate(0, 0, in.Days), Status: "open", By: u.ID, ByName: u.Name, CreatedAt: now, UpdatedAt: now}
	// PhonePe through AnnexOne's gateway, when it is on: the payer opens a checkout from the link's page (payLinkCheckout).
	l.Gateway = a.onlineFor(ctx, co)
	l.WebOrderID = in.WebOrderID
	if _, err := a.db.Collection("pay_links").InsertOne(ctx, l); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "made payment link", "pay_links", l.ID, l.Code+" · "+rupees(l.AmountPaise)+" · "+cmpOr(l.Name, "anyone"), nil, l); err != nil {
		log.Printf("activity log: %v", err)
	}
	a.changed(tenant(c), "paylinks", "")
	ok(c, 201, "Payment link "+l.Code+" made", l)
}

// phoneDigits is an Indian phone number as its last ten digits, without +91 or a leading 0.
func phoneDigits(phone string) string {
	d := strings.TrimPrefix(strings.TrimPrefix(strings.Map(func(r rune) rune {
		if r >= '0' && r <= '9' {
			return r
		}
		return -1
	}, phone), "91"), "0")
	if len(d) > 10 {
		d = d[len(d)-10:]
	}
	return d
}

// payLinkOf is the company's link the route names.
func (a *App) payLinkOf(c *gin.Context) (PayLink, bool) {
	var l PayLink
	if err := a.db.Collection("pay_links").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&l); err != nil {
		fail(c, 404, "This payment link is not there any more")
		return l, false
	}
	return l, true
}

// refreshPayLink asks PhonePe how a link's tries stand, at most every 15 seconds unless forced, and marks it paid when
// one completed. A link cancelled while a try was open is asked too for 30 minutes, as that try may still be paid.
func (a *App) refreshPayLink(ctx context.Context, l *PayLink, force bool) error {
	recent := time.Since(l.TriedAt) < 30*time.Minute
	if len(l.Orders) == 0 || l.Status == "paid" || (l.Status == "cancelled" && !recent) || (!force && time.Since(l.CheckedAt) < 15*time.Second) {
		return nil
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	_, _ = a.db.Collection("pay_links").UpdateOne(ctx, bson.M{"_id": l.ID}, bson.M{"$set": bson.M{"chk": now}})
	l.CheckedAt = now
	order, paid, _, err := a.firstPaid(ctx, l.Orders)
	if err != nil || order == "" {
		return err
	}
	if a.markLinkPaid(ctx, l, paid) {
		a.recordSplit(ctx, l.TenantID, "paylink", l.ID, l.Code, l.Name, order, l.AmountPaise, paid)
	}
	return nil
}

// markLinkPaid marks a link paid once, and tells the business.
func (a *App) markLinkPaid(ctx context.Context, l *PayLink, paid PaidBy) bool {
	from := []string{"open", "claimed"}
	if paid.Method == "phonepe" {
		from = append(from, "cancelled") // money PhonePe took is paid, whatever the link said meanwhile
	}
	res, err := a.db.Collection("pay_links").UpdateOne(ctx, bson.M{"_id": l.ID, "st": bson.M{"$in": from}}, bson.M{"$set": bson.M{"st": "paid", "paid": paid, "u_at": time.Now().UTC().Truncate(time.Millisecond)}})
	if err != nil || res.ModifiedCount == 0 {
		return false
	}
	l.Status, l.Paid = "paid", &paid
	how := map[string]string{"phonepe": "on PhonePe", "upi": "by UPI", "bank": "by bank transfer", "cash": "in cash"}[paid.Method]
	a.notice(ctx, l.TenantID, Notice{Kind: noticePayment, Text: cmpOr(l.Name, "A customer")+" paid "+rupees(l.AmountPaise)+" "+how+" on payment link "+l.Code, Link: "/links?tab=pay", From: l.Name, Ref: l.Code}, false)
	a.changed(l.TenantID, "paylinks", "")
	return true
}

// checkPayLink: POST /api/paylinks/:id/check asks PhonePe again.
func (a *App) checkPayLink(c *gin.Context) {
	l, found := a.payLinkOf(c)
	if !found {
		return
	}
	if err := a.refreshPayLink(c.Request.Context(), &l, true); err != nil {
		operationError(c, err)
		return
	}
	words := map[string]string{"paid": "Paid", "cancelled": "Cancelled", "claimed": "The customer says they paid directly; check your bank and mark it paid"}[l.shown().Status]
	ok(c, 200, cmpOr(words, "Not paid yet"), l.shown())
}

// cancelPayLink: POST /api/paylinks/:id/cancel closes an open link, on PhonePe too.
func (a *App) cancelPayLink(c *gin.Context) {
	l, found := a.payLinkOf(c)
	if !found {
		return
	}
	ctx := c.Request.Context()
	if l.Status == "paid" || l.Status == "cancelled" {
		fail(c, 409, "This link is "+l.Status+" already")
		return
	}
	// A try open on PhonePe may have been paid meanwhile: say so rather than cancel.
	if a.refreshPayLink(ctx, &l, true) == nil && l.Status == "paid" {
		fail(c, 409, "This link was paid meanwhile")
		return
	}
	if _, err := a.db.Collection("pay_links").UpdateOne(ctx, bson.M{"_id": l.ID, "st": bson.M{"$in": []string{"open", "claimed"}}}, bson.M{"$set": bson.M{"st": "cancelled", "u_at": time.Now().UTC().Truncate(time.Millisecond)}}); err != nil {
		dbError(c, err)
		return
	}
	a.changed(tenant(c), "paylinks", "")
	ok(c, 200, "Payment link "+l.Code+" cancelled", nil)
}

// markPayLink: POST /api/paylinks/:id/paid {method: upi|bank|cash, ref}: the business got the money directly.
func (a *App) markPayLink(c *gin.Context) {
	var in struct {
		Method string `json:"method"`
		Ref    string `json:"ref"`
	}
	if c.ShouldBindJSON(&in) != nil || (in.Method != "upi" && in.Method != "bank" && in.Method != "cash") || len(in.Ref) > 40 {
		fail(c, 400, "Say how it was paid: UPI, bank transfer or cash, with its reference if any")
		return
	}
	l, found := a.payLinkOf(c)
	if !found {
		return
	}
	if l.Status != "open" && l.Status != "claimed" {
		fail(c, 409, "This link is "+l.Status+" already")
		return
	}
	ref := strings.TrimSpace(in.Ref)
	if ref == "" && l.Claim != nil {
		ref = l.Claim.Ref
	}
	if !a.markLinkPaid(c.Request.Context(), &l, PaidBy{At: time.Now().UTC().Truncate(time.Millisecond), Method: in.Method, Ref: ref, By: actor(c).Name}) {
		fail(c, 409, "This link changed meanwhile; reload it")
		return
	}
	ok(c, 200, "Payment link "+l.Code+" marked paid", l)
}

// ----- the payment page, /pay/<token> -----

func (a *App) linkByToken(ctx context.Context, token string) (PayLink, error) {
	var l PayLink
	if len(token) < 16 || len(token) > 40 {
		return l, mongo.ErrNoDocuments
	}
	return l, a.db.Collection("pay_links").FindOne(ctx, bson.M{"tok": token}).Decode(&l)
}

// publicPayLink: GET /api/public/pay/:token, what the payer sees: the business, the amount, and how to pay it.
func (a *App) publicPayLink(c *gin.Context) {
	ctx := c.Request.Context()
	l, err := a.linkByToken(ctx, c.Param("token"))
	if err != nil {
		fail(c, 404, "This payment link does not exist")
		return
	}
	if err := a.refreshPayLink(ctx, &l, false); err != nil {
		log.Printf("payments: checking %s: %v", l.Code, err)
	}
	var co Company
	if err := a.readCompany(ctx, l.TenantID, &co); err != nil {
		dbError(c, err)
		return
	}
	l = l.shown()
	open := l.Status == "open" || l.Status == "claimed"
	page := gin.H{"code": l.Code, "amountPaise": l.AmountPaise, "purpose": l.Purpose, "name": l.Name, "status": l.Status, "expiresAt": l.ExpiresAt, "createdAt": l.CreatedAt,
		"business": gin.H{"name": co.Name, "city": co.City, "state": co.State, "phone": co.Phone, "gstin": co.GSTIN}}
	if l.Paid != nil {
		page["paid"] = gin.H{"at": l.Paid.At, "method": l.Paid.Method}
	}
	if l.Claim != nil {
		page["claim"] = gin.H{"at": l.Claim.At, "ref": l.Claim.Ref}
	}
	if open {
		if l.Gateway && a.onlineFor(ctx, co) {
			page["phonepe"] = true
		}
		if co.UPI != "" {
			page["upi"] = gin.H{"vpa": co.UPI, "name": cmpOr(func() string {
				if co.Bank != nil {
					return co.Bank.Holder
				}
				return ""
			}(), co.Name)}
		}
		if co.Bank != nil && co.Bank.Account != "" {
			page["bank"] = co.Bank
		}
	}
	c.Header("Cache-Control", "no-store")
	c.Header("X-Robots-Tag", "noindex, nofollow")
	ok(c, 200, "Payment", page)
}

// payLinkCheckout: POST /api/public/pay/:token/phonepe opens PhonePe for the link on AnnexOne's gateway and gives its page.
// A try made in the last 15 minutes is given again, so a second tap does not make a second order; a link takes up to
// 10 tries.
func (a *App) payLinkCheckout(c *gin.Context) {
	ctx := c.Request.Context()
	l, err := a.linkByToken(ctx, c.Param("token"))
	if err != nil {
		fail(c, 404, "This payment link does not exist")
		return
	}
	if err := a.refreshPayLink(ctx, &l, true); err != nil {
		log.Printf("payments: checking %s: %v", l.Code, err)
	}
	if s := l.shown().Status; s != "open" && s != "claimed" {
		fail(c, 409, "This payment link is "+s)
		return
	}
	var co Company
	if err := a.readCompany(ctx, l.TenantID, &co); err != nil {
		dbError(c, err)
		return
	}
	if !l.Gateway || !a.onlineFor(ctx, co) {
		fail(c, 409, "This link takes direct payments only; pay "+co.Name+" by UPI or bank transfer")
		return
	}
	if l.URL != "" && time.Since(l.TriedAt) < 15*time.Minute {
		ok(c, 200, "Opening PhonePe", gin.H{"redirectUrl": l.URL})
		return
	}
	if len(l.Orders) >= 10 {
		fail(c, 429, "This link was tried many times; pay by UPI or bank transfer, or ask "+co.Name+" for a new one")
		return
	}
	order := l.Order
	if len(l.Orders) > 0 {
		order = fmt.Sprintf("%s-%d", l.Order, len(l.Orders)+1)
	}
	page, err := a.checkout(ctx, order, l.AmountPaise, cmpOr(l.Purpose, "Payment to "+co.Name), a.siteBase(c)+"/pay/"+l.Token, co)
	if err != nil {
		operationError(c, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.db.Collection("pay_links").UpdateOne(ctx, bson.M{"_id": l.ID}, bson.M{"$push": bson.M{"ords": order}, "$set": bson.M{"url": page, "t_at": now}}); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Opening PhonePe", gin.H{"redirectUrl": page})
}

// claimPayLink: POST /api/public/pay/:token/claim {ref, name, note}: the payer paid directly and gives the reference.
func (a *App) claimPayLink(c *gin.Context) {
	var in struct {
		Ref  string `json:"ref"`
		Name string `json:"name"`
		Note string `json:"note"`
	}
	if c.ShouldBindJSON(&in) != nil || !refWord.MatchString(strings.TrimSpace(in.Ref)) || len(in.Name) > 100 || len(in.Note) > 300 {
		fail(c, 400, "Enter the payment's reference (UTR or UPI reference), 6 to 40 letters and digits")
		return
	}
	ctx := c.Request.Context()
	l, err := a.linkByToken(ctx, c.Param("token"))
	if err != nil {
		fail(c, 404, "This payment link does not exist")
		return
	}
	if s := l.shown().Status; s != "open" && s != "claimed" {
		fail(c, 409, "This payment link is "+s)
		return
	}
	claim := PayClaim{At: time.Now().UTC().Truncate(time.Millisecond), Ref: strings.ToUpper(strings.TrimSpace(in.Ref)), Name: shortText(in.Name, 100), Note: shortText(in.Note, 300)}
	if _, err := a.db.Collection("pay_links").UpdateOne(ctx, bson.M{"_id": l.ID, "st": bson.M{"$in": []string{"open", "claimed"}}}, bson.M{"$set": bson.M{"st": "claimed", "claim": claim, "u_at": claim.At}}); err != nil {
		dbError(c, err)
		return
	}
	a.notice(ctx, l.TenantID, Notice{Kind: noticePayment, Text: cmpOr(claim.Name, l.Name, "A customer")+" says they paid "+rupees(l.AmountPaise)+" directly for "+l.Code+" (reference "+claim.Ref+"); check your bank, then mark it paid", Link: "/links?tab=pay", From: cmpOr(claim.Name, l.Name), Ref: l.Code}, false)
	a.changed(l.TenantID, "paylinks", "")
	ok(c, 200, "Thank you. "+"The business will confirm your payment once it reaches them.", nil)
}

// phonePeWebhook: POST /api/public/phonepe/root (AnnexOne's gateway; /phonepe/<a company> from before v1.20 is heard
// the same), PhonePe telling of an order. Its word is not taken: the order's status is asked of PhonePe's API, so a
// made-up call changes nothing. The order's ID says what it pays: AOP a plan, AOL a payment link, AOW a web order.
func (a *App) phonePeWebhook(c *gin.Context) {
	var in struct {
		Event   string `json:"event"`
		Payload struct {
			MerchantOrderID string `json:"merchantOrderId"`
		} `json:"payload"`
	}
	raw, _ := io.ReadAll(io.LimitReader(c.Request.Body, 1<<16))
	_ = json.Unmarshal(raw, &in)
	order := strings.TrimSpace(in.Payload.MerchantOrderID)
	if order == "" || len(order) > 63 {
		c.Status(200)
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	switch {
	case strings.HasPrefix(order, "AOP"):
		var o PlanOrder
		if a.db.Collection("plan_orders").FindOne(ctx, bson.M{"_id": order}).Decode(&o) == nil {
			if err := a.refreshPlanOrder(ctx, &o); err != nil {
				log.Printf("payments: webhook for plan order %s: %v", order, err)
			}
		}
	case strings.HasPrefix(order, "AOL"):
		var l PayLink
		if a.db.Collection("pay_links").FindOne(ctx, bson.M{"ords": order}).Decode(&l) == nil {
			if err := a.refreshPayLink(ctx, &l, true); err != nil {
				log.Printf("payments: webhook for link %s: %v", l.Code, err)
			}
		}
	case strings.HasPrefix(order, "AOW"):
		var w WebOrder
		if a.db.Collection("web_orders").FindOne(ctx, bson.M{"pay.ords": order}).Decode(&w) == nil {
			if err := a.refreshWebPay(ctx, &w, true); err != nil {
				log.Printf("payments: webhook for web order %s: %v", w.Code, err)
			}
		}
	}
	c.Status(200)
}

// ----- plans -----

// planPayInfo: GET /api/plans/pay, how plans can be paid now and the account's orders.
func (a *App) planPayInfo(c *gin.Context) {
	ctx := c.Request.Context()
	g, err := a.gateway(ctx, "root")
	if err != nil {
		dbError(c, err)
		return
	}
	owner, err := a.ownerOf(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	orders := []PlanOrder{}
	cur, err := a.db.Collection("plan_orders").Find(ctx, bson.M{"own": owner}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(30))
	if err == nil {
		err = cur.All(ctx, &orders)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	info := gin.H{"phonepe": g.Set, "sandbox": g.Set && !g.Live, "orders": orders, "owner": actor(c).Role == "owner"}
	if g.Bank != nil && g.Bank.Account != "" {
		info["bank"] = g.Bank
	}
	if g.UPI != "" {
		info["upi"] = g.UPI
	}
	ok(c, 200, "Plan payments", info)
}

// buyPlan: POST /api/plans/:id/buy {method: phonepe | bank, ref}: the owner pays for a plan. PhonePe answers with the
// page to pay on; a bank transfer's reference waits for root to approve it.
func (a *App) buyPlan(c *gin.Context) {
	var in struct {
		Method string `json:"method"`
		Ref    string `json:"ref"`
	}
	if c.ShouldBindJSON(&in) != nil || (in.Method != "phonepe" && in.Method != "bank") {
		fail(c, 400, "Pay with PhonePe, or by bank transfer with its reference")
		return
	}
	u := actor(c)
	if u.Role != "owner" {
		fail(c, 403, "Only the account's owner buys a plan")
		return
	}
	ctx := c.Request.Context()
	if !a.siteFlags(ctx).PlansPage {
		fail(c, 409, "Plans are not open yet")
		return
	}
	var p Plan
	if err := a.db.Collection("plans").FindOne(ctx, bson.M{"_id": c.Param("id"), "on": true}).Decode(&p); err != nil {
		fail(c, 404, "This plan is not offered now")
		return
	}
	if p.PricePaise < 100 {
		fail(c, 409, p.Name+" is free; ask AnnexOne for it from Customer care")
		return
	}
	owner, err := a.ownerOf(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	var co Company
	_ = a.readCompany(ctx, tenant(c), &co)
	now := time.Now().UTC().Truncate(time.Millisecond)
	o := PlanOrder{ID: "AOP" + randomWord(20, payAlphabet), Owner: owner, TenantID: tenant(c), Company: co.Name, OwnerName: u.Name, PlanID: p.ID, PlanName: p.Name, AmountPaise: p.PricePaise, Days: p.Days, Method: in.Method, CreatedAt: now, UpdatedAt: now}
	g, err := a.gateway(ctx, "root")
	if err != nil {
		dbError(c, err)
		return
	}
	if in.Method == "bank" {
		ref := strings.ToUpper(strings.TrimSpace(in.Ref))
		if !refWord.MatchString(ref) {
			fail(c, 400, "Enter the transfer's reference (UTR), 6 to 40 letters and digits")
			return
		}
		if (g.Bank == nil || g.Bank.Account == "") && g.UPI == "" {
			fail(c, 409, "AnnexOne takes no bank transfers for plans now; pay with PhonePe")
			return
		}
		if n, _ := a.db.Collection("plan_orders").CountDocuments(ctx, bson.M{"own": owner, "st": "claimed"}); n >= 3 {
			fail(c, 429, "Three transfers already wait for AnnexOne to check them")
			return
		}
		o.State, o.Ref = "claimed", ref
		if _, err := a.db.Collection("plan_orders").InsertOne(ctx, o); err != nil {
			dbError(c, err)
			return
		}
		ok(c, 201, "Thank you. AnnexOne starts "+p.Name+" once the transfer reaches it; you will see a notice.", gin.H{"order": o})
		return
	}
	pp, gw, err := a.phonePeOf(ctx, "root")
	if err != nil {
		dbError(c, err)
		return
	}
	if !gw {
		fail(c, 409, "AnnexOne takes no online payments for plans yet")
		return
	}
	o.State = "pending"
	var out struct {
		OrderID     string `json:"orderId"`
		RedirectURL string `json:"redirectUrl"`
	}
	body := gin.H{"merchantOrderId": o.ID, "amount": o.AmountPaise, "expireAfter": 1200, "metaInfo": gin.H{"udf1": p.ID, "udf2": shortText(co.Name, 200)},
		"paymentFlow": gin.H{"type": "PG_CHECKOUT", "message": "AnnexOne " + p.Name, "merchantUrls": gin.H{"redirectUrl": a.siteBase(c) + "/plans?order=" + o.ID}}}
	if err := pp.call(ctx, "POST", "/checkout/v2/pay", body, &out); err != nil {
		operationError(c, err)
		return
	}
	if !strings.HasPrefix(out.RedirectURL, "https://") {
		fail(c, 502, "PhonePe gave no page to pay on; try again")
		return
	}
	if _, err := a.db.Collection("plan_orders").InsertOne(ctx, o); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 201, "Opening PhonePe", gin.H{"order": o, "redirectUrl": out.RedirectURL})
}

// planOrder: GET /api/plans/orders/:id, an order of the account's, asked of PhonePe again while it is pending.
func (a *App) planOrder(c *gin.Context) {
	ctx := c.Request.Context()
	owner, err := a.ownerOf(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	var o PlanOrder
	if err := a.db.Collection("plan_orders").FindOne(ctx, bson.M{"_id": c.Param("id"), "own": owner}).Decode(&o); err != nil {
		fail(c, 404, "This order is not there")
		return
	}
	if err := a.refreshPlanOrder(ctx, &o); err != nil {
		operationError(c, err)
		return
	}
	words := map[string]string{"paid": o.PlanName + " is on", "failed": "The payment did not go through", "pending": "Waiting for PhonePe", "claimed": "Waiting for AnnexOne to check the transfer", "rejected": "AnnexOne turned the transfer down"}[o.State]
	ok(c, 200, words, o)
}

// refreshPlanOrder asks PhonePe how a pending order stands, and starts the plan once it is paid.
func (a *App) refreshPlanOrder(ctx context.Context, o *PlanOrder) error {
	if o.State != "pending" || o.Method != "phonepe" {
		return nil
	}
	pp, gw, err := a.phonePeOf(ctx, "root")
	if err != nil || !gw {
		return err
	}
	var st phonePeStatus
	if err := pp.call(ctx, "GET", "/checkout/v2/order/"+url.PathEscape(o.ID)+"/status?details=true", nil, &st); err != nil {
		return err
	}
	switch st.State {
	case "COMPLETED":
		return a.planPaid(ctx, o, st.completed())
	case "FAILED":
		if _, err := a.db.Collection("plan_orders").UpdateOne(ctx, bson.M{"_id": o.ID, "st": "pending"}, bson.M{"$set": bson.M{"st": "failed", "u_at": time.Now().UTC()}}); err != nil {
			return err
		}
		o.State = "failed"
	}
	return nil
}

// planPaid starts (or lengthens) the paid plan as the account's subscription, once per order.
func (a *App) planPaid(ctx context.Context, o *PlanOrder, paid PaidBy) error {
	now := time.Now().UTC().Truncate(time.Millisecond)
	res, err := a.db.Collection("plan_orders").UpdateOne(ctx, bson.M{"_id": o.ID, "st": bson.M{"$in": []string{"pending", "claimed"}}}, bson.M{"$set": bson.M{"st": "paid", "paid": paid, "u_at": now}})
	if err != nil {
		return err
	}
	if res.ModifiedCount == 0 {
		return a.db.Collection("plan_orders").FindOne(ctx, bson.M{"_id": o.ID}).Decode(o)
	}
	o.State, o.Paid = "paid", &paid
	sub := Subscription{ID: o.Owner, Plan: o.PlanID, From: now, Note: "Paid " + rupees(o.AmountPaise) + " (" + map[string]string{"phonepe": "PhonePe", "upi": "UPI", "bank": "bank transfer"}[paid.Method] + ", order " + o.ID + ")", By: cmpOr(paid.By, "Payment"), At: now}
	start := now
	var old Subscription
	if a.db.Collection("subscriptions").FindOne(ctx, bson.M{"_id": o.Owner}).Decode(&old) == nil && old.Plan == o.PlanID && !old.Full {
		sub.From = old.From
		// Days left of the same plan come on top.
		if old.EndsAt != nil && old.EndsAt.After(now) {
			start = *old.EndsAt
		}
	}
	if o.Days > 0 {
		end := start.AddDate(0, 0, o.Days)
		sub.EndsAt = &end
		o.EndsAt = &end
	}
	if _, err := a.db.Collection("subscriptions").ReplaceOne(ctx, bson.M{"_id": o.Owner}, sub, options.Replace().SetUpsert(true)); err != nil {
		return err
	}
	_, _ = a.db.Collection("plan_orders").UpdateOne(ctx, bson.M{"_id": o.ID}, bson.M{"$set": bson.M{"to": o.EndsAt}})
	a.accessChanged(ctx, o.Owner)
	text := "Thank you for your payment: your account is on " + o.PlanName
	if sub.EndsAt != nil {
		text += " until " + dayLabel(sub.EndsAt.Add(-time.Second))
	}
	a.notice(ctx, o.TenantID, Notice{Kind: noticePlan, Text: text, Link: "/plans", Ref: o.PlanName}, false)
	return nil
}

// ----- the master console: root's gateway and plan payments -----

// rootPayments: GET /api/root/payments, root's PhonePe gateway, its bank details and every plan order, newest first.
func (a *App) rootPayments(c *gin.Context) {
	ctx := c.Request.Context()
	g, err := a.gateway(ctx, "root")
	if err != nil {
		dbError(c, err)
		return
	}
	orders := []PlanOrder{}
	cur, err := a.db.Collection("plan_orders").Find(ctx, bson.M{}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(200))
	if err == nil {
		err = cur.All(ctx, &orders)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Payments", gin.H{"gateway": g, "orders": orders, "webhook": a.siteBase(c) + "/api/public/phonepe/root"})
}

// saveRootPayments: PUT /api/root/payments {clientId, clientSecret, clientVersion, live, bank, upi}.
func (a *App) saveRootPayments(c *gin.Context) { a.saveGateway(c, "root", true) }

// decidePlanOrder: POST /api/root/plan-orders/:id {approve: true} starts the plan of a bank transfer that reached root,
// {reject: "why"} turns it down; {check: true} asks PhonePe again.
func (a *App) decidePlanOrder(c *gin.Context) {
	var in struct {
		Approve bool    `json:"approve"`
		Check   bool    `json:"check"`
		Reject  *string `json:"reject"`
	}
	if c.ShouldBindJSON(&in) != nil {
		fail(c, 400, "Approve, reject or check the order")
		return
	}
	ctx := c.Request.Context()
	var o PlanOrder
	if err := a.db.Collection("plan_orders").FindOne(ctx, bson.M{"_id": c.Param("id")}).Decode(&o); err != nil {
		fail(c, 404, "This order is not there")
		return
	}
	switch {
	case in.Check:
		if err := a.refreshPlanOrder(ctx, &o); err != nil {
			operationError(c, err)
			return
		}
		ok(c, 200, "The order is "+o.State, o)
	case in.Approve:
		if o.State != "claimed" && o.State != "pending" {
			fail(c, 409, "This order is "+o.State)
			return
		}
		if err := a.planPaid(ctx, &o, PaidBy{At: time.Now().UTC().Truncate(time.Millisecond), Method: map[bool]string{true: "phonepe", false: "bank"}[o.Method == "phonepe"], Ref: o.Ref, By: actor(c).Name}); err != nil {
			operationError(c, err)
			return
		}
		_ = a.auditChange(ctx, c, "approved plan payment", "plan_orders", o.ID, o.Company+" · "+o.PlanName+" · "+rupees(o.AmountPaise), nil, o)
		ok(c, 200, o.Company+" is on "+o.PlanName, o)
	case in.Reject != nil:
		why := shortText(*in.Reject, 200)
		res, err := a.db.Collection("plan_orders").UpdateOne(ctx, bson.M{"_id": o.ID, "st": "claimed"}, bson.M{"$set": bson.M{"st": "rejected", "why": why, "u_at": time.Now().UTC()}})
		if err != nil {
			dbError(c, err)
			return
		}
		if res.ModifiedCount == 0 {
			fail(c, 409, "Only a bank transfer waiting to be checked can be turned down")
			return
		}
		a.notice(ctx, o.TenantID, Notice{Kind: noticePlan, Text: "AnnexOne could not find your transfer "+o.Ref+" for "+o.PlanName+strings.TrimSuffix(": "+why, ": "), Link: "/plans", Ref: o.Ref}, false)
		_ = a.auditChange(ctx, c, "rejected plan payment", "plan_orders", o.ID, o.Company+" · "+o.PlanName, nil, nil)
		ok(c, 200, "Turned down", nil)
	default:
		fail(c, 400, "Approve, reject or check the order")
	}
}

// paymentRoutes: payment links and the company's online payments (feature links), and paying for plans (every plan).
func (a *App) paymentRoutes(api *gin.RouterGroup) {
	links := api.Group("/paylinks", a.permit("payments"))
	links.GET("", a.listPayLinks)
	links.POST("", a.rateLimit("paylink-new", 60, time.Hour), a.createPayLink)
	one := links.Group("/:id", a.ownData(owner{coll: "pay_links", param: "id"}))
	one.POST("/check", a.rateLimit("paylink-check", 30, time.Minute), a.checkPayLink)
	one.POST("/cancel", a.cancelPayLink)
	one.POST("/paid", a.markPayLink)
	// Online payments through AnnexOne's gateway, what is due and what was paid out (splits.go).
	api.GET("/payouts", a.permit("payments"), a.payouts)
	plans := api.Group("/plans")
	plans.GET("/pay", a.planPayInfo)
	plans.POST("/:id/buy", a.rateLimit("plan-buy", 10, time.Hour), a.buyPlan)
	plans.GET("/orders/:id", a.rateLimit("plan-order", 60, time.Minute), a.planOrder)
}
