package app

import (
	"context"
	"fmt"
	"log"
	"net/url"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Split payments: AnnexOne has one PhonePe merchant account (root's gateway, master console → Plans → Payments), and
// every business's online payments go through it: retail orders paid at checkout on a shopping link, and payment
// links. No business keeps a PhonePe Client ID of its own.
//
// Each completed payment is split in AnnexOne's books (pay_splits): the amount, AnnexOne's fee (root's FeeBps, a
// percentage of each payment) and the business's share, the net. Shares stay due until root pays the business out to
// the bank account or UPI ID in its Settings → Business and records the transfer (a settlement, pay_settlements),
// which turns those shares settled. A refund (a paid web order the business turns down) goes back to the buyer from
// AnnexOne's account on PhonePe and enters the books as a share of its own, the payment's net taken back, so a share
// already paid out comes off the next settlement.
//
// PhonePe's own split settlement, when PhonePe turns it on for the account, settles in the same way; these books then
// still say which business each payment belongs to.

// PaySplit is one payment AnnexOne's gateway took for a business, or one refund of it (negative amounts).
type PaySplit struct {
	ID           string     `bson:"_id" json:"id"` // the PhonePe order (or refund) it is
	TenantID     string     `bson:"tid" json:"-"`
	Company      string     `bson:"co_n,omitempty" json:"company,omitempty"`
	Source       string     `bson:"src" json:"source"` // web (a shopping link's order), paylink, or refund
	SourceID     string     `bson:"src_id" json:"-"`
	Code         string     `bson:"code" json:"code"` // WEB-… or PAY-…
	Name         string     `bson:"name,omitempty" json:"name,omitempty"`
	AmountPaise  int64      `bson:"amt" json:"amountPaise"`
	FeeBps       int64      `bson:"fee_bps,omitempty" json:"feeBps"`
	FeePaise     int64      `bson:"fee" json:"feePaise"`
	NetPaise     int64      `bson:"net" json:"netPaise"`
	Ref          string     `bson:"ref,omitempty" json:"ref,omitempty"`   // PhonePe's transaction ID
	Mode         string     `bson:"mode,omitempty" json:"mode,omitempty"` // UPI_INTENT, CARD…
	State        string     `bson:"st" json:"state"`                      // due, settled; refunded on a payment refunded since
	SettlementID string     `bson:"stl,omitempty" json:"settlementId,omitempty"`
	PaidAt       time.Time  `bson:"at" json:"paidAt"`
	SettledAt    *time.Time `bson:"stl_at,omitempty" json:"settledAt,omitempty"`
}

// Settlement is root paying a business its due shares: one bank transfer or UPI payment, with its reference (UTR).
type Settlement struct {
	ID          string    `bson:"_id" json:"id"`
	TenantID    string    `bson:"tid" json:"-"`
	Company     string    `bson:"co_n,omitempty" json:"company,omitempty"`
	AmountPaise int64     `bson:"amt" json:"amountPaise"`
	Count       int       `bson:"n" json:"count"`
	Method      string    `bson:"m" json:"method"` // bank or upi
	To          string    `bson:"to,omitempty" json:"to,omitempty"`
	Ref         string    `bson:"ref" json:"ref"`
	By          string    `bson:"by,omitempty" json:"by,omitempty"`
	At          time.Time `bson:"at" json:"at"`
}

// maxFeeBps: AnnexOne's fee is at most 10% of a payment.
const maxFeeBps = 1000

// ----- the one gateway -----

// rootPhonePe is AnnexOne's PhonePe account, or false when root has not connected one.
func (a *App) rootPhonePe(ctx context.Context) (phonePe, bool, error) {
	return a.phonePeOf(ctx, "root")
}

// onlineFor says whether a business can be paid online now: AnnexOne's gateway is connected and the business has
// given the account its shares are paid out to.
func (a *App) onlineFor(ctx context.Context, co Company) bool {
	g, err := a.gateway(ctx, "root")
	return err == nil && g.Set && directTo(co)
}

// checkout opens a PhonePe Standard Checkout order on AnnexOne's account and gives the page to pay on. The order's
// udf1 names the business it is for, so PhonePe's own reports say it too.
func (a *App) checkout(ctx context.Context, order string, amount int64, message, redirect string, co Company) (string, error) {
	pp, on, err := a.rootPhonePe(ctx)
	if err != nil {
		return "", err
	}
	if !on {
		return "", businessError("Online payments are not on right now; pay the business directly")
	}
	var out struct {
		RedirectURL string `json:"redirectUrl"`
	}
	body := gin.H{"merchantOrderId": order, "amount": amount, "expireAfter": 1200, "metaInfo": gin.H{"udf1": co.ID, "udf2": shortText(co.Name, 200)},
		"paymentFlow": gin.H{"type": "PG_CHECKOUT", "message": shortText(message, 100), "merchantUrls": gin.H{"redirectUrl": redirect}}}
	if err := pp.call(ctx, "POST", "/checkout/v2/pay", body, &out); err != nil {
		return "", err
	}
	if !strings.HasPrefix(out.RedirectURL, "https://") {
		return "", businessError("PhonePe gave no page to pay on; try again")
	}
	return out.RedirectURL, nil
}

// checkoutState asks PhonePe how one of AnnexOne's checkout orders stands.
func (a *App) checkoutState(ctx context.Context, order string) (phonePeStatus, error) {
	var st phonePeStatus
	pp, on, err := a.rootPhonePe(ctx)
	if err != nil || !on {
		return st, cmpErr(err, businessError("Online payments are not on right now"))
	}
	err = pp.call(ctx, "GET", "/checkout/v2/order/"+url.PathEscape(order)+"/status?details=true", nil, &st)
	return st, err
}

// firstPaid asks PhonePe about a payment's tries, newest first, and gives the one that completed; done says no try
// can complete any more (every one failed).
func (a *App) firstPaid(ctx context.Context, orders []string) (order string, paid PaidBy, done bool, err error) {
	failed := 0
	for i := len(orders) - 1; i >= 0; i-- {
		st, e := a.checkoutState(ctx, orders[i])
		if e != nil {
			return "", paid, false, e
		}
		switch st.State {
		case "COMPLETED":
			return orders[i], st.completed(), true, nil
		case "FAILED":
			failed++
		}
	}
	return "", paid, failed == len(orders) && len(orders) > 0, nil
}

func cmpErr(err, other error) error {
	if err != nil {
		return err
	}
	return other
}

// refund sends a payment back to the buyer from AnnexOne's account on PhonePe (Refund API), under its own ID.
func (a *App) refund(ctx context.Context, order, refundID string, amount int64) error {
	pp, on, err := a.rootPhonePe(ctx)
	if err != nil || !on {
		return cmpErr(err, businessError("AnnexOne's PhonePe is not connected, so the payment cannot go back; ask AnnexOne"))
	}
	var out struct {
		State string `json:"state"`
	}
	if err := pp.call(ctx, "POST", "/payments/v2/refund", gin.H{"merchantRefundId": refundID, "originalMerchantOrderId": order, "amount": amount}, &out); err != nil {
		return err
	}
	if out.State == "FAILED" {
		return businessError("PhonePe could not send the payment back; ask AnnexOne")
	}
	return nil
}

// ----- the books -----

// feeBps is AnnexOne's fee now.
func (a *App) feeBps(ctx context.Context) int64 {
	g, err := a.gateway(ctx, "root")
	if err != nil {
		return 0
	}
	return min(max(g.FeeBps, 0), maxFeeBps)
}

// recordSplit enters a completed payment in the books, once per PhonePe order.
func (a *App) recordSplit(ctx context.Context, tid, source, sourceID, code, name, order string, amount int64, paid PaidBy) {
	var co Company
	_ = a.readCompany(ctx, tid, &co)
	bps := a.feeBps(ctx)
	fee := (amount*bps + 5000) / 10000
	s := PaySplit{ID: order, TenantID: tid, Company: co.Name, Source: source, SourceID: sourceID, Code: code, Name: name, AmountPaise: amount, FeeBps: bps, FeePaise: fee, NetPaise: amount - fee,
		Ref: paid.Ref, Mode: paid.Mode, State: "due", PaidAt: paid.At}
	if _, err := a.db.Collection("pay_splits").InsertOne(ctx, s); err != nil && !mongo.IsDuplicateKeyError(err) {
		log.Printf("payments: recording the share of %s (%s) failed: %v", code, order, err)
	}
}

// refundSplit enters a refund. A share not yet paid out is simply owed no more (refunded); one root already paid out
// stays settled, and its net comes back off the business's next settlement as a share of its own, negative.
func (a *App) refundSplit(ctx context.Context, order, refundID string) {
	var s PaySplit
	if a.db.Collection("pay_splits").FindOne(ctx, bson.M{"_id": order}).Decode(&s) != nil {
		return
	}
	if res, err := a.db.Collection("pay_splits").UpdateOne(ctx, bson.M{"_id": order, "st": "due"}, bson.M{"$set": bson.M{"st": "refunded"}}); err != nil || res.ModifiedCount > 0 {
		return
	}
	back := PaySplit{ID: refundID, TenantID: s.TenantID, Company: s.Company, Source: "refund", SourceID: s.SourceID, Code: s.Code, Name: s.Name, AmountPaise: -s.AmountPaise, FeeBps: s.FeeBps, FeePaise: -s.FeePaise, NetPaise: -s.NetPaise,
		State: "due", PaidAt: time.Now().UTC().Truncate(time.Millisecond)}
	if _, err := a.db.Collection("pay_splits").InsertOne(ctx, back); err != nil && !mongo.IsDuplicateKeyError(err) {
		log.Printf("payments: recording the refund of %s failed: %v", s.Code, err)
	}
}

// dueOf adds up a business's shares not yet paid out.
func (a *App) dueOf(ctx context.Context, tid string) (int64, int, error) {
	cur, err := a.db.Collection("pay_splits").Aggregate(ctx, bson.A{
		bson.M{"$match": bson.M{"tid": tid, "st": "due"}},
		bson.M{"$group": bson.M{"_id": nil, "net": bson.M{"$sum": "$net"}, "n": bson.M{"$sum": 1}}},
	})
	if err != nil {
		return 0, 0, err
	}
	var rows []struct {
		Net int64 `bson:"net"`
		N   int   `bson:"n"`
	}
	if err = cur.All(ctx, &rows); err != nil || len(rows) == 0 {
		return 0, 0, err
	}
	return rows[0].Net, rows[0].N, nil
}

// payoutTo is where a business's shares go: its UPI ID, else its bank account, in words for root.
func payoutTo(co Company) (method, to string) {
	if co.Bank != nil && co.Bank.Account != "" && co.Bank.IFSC != "" {
		return "bank", cmpOr(co.Bank.Holder, co.Name) + " · " + co.Bank.Account + " · " + co.Bank.IFSC
	}
	if co.UPI != "" {
		return "upi", co.UPI
	}
	return "", ""
}

// ----- the business: Settings → Payments -----

// payouts: GET /api/payouts, online payments through AnnexOne: whether they are on, the fee, where shares go, what
// is due, and the latest payments and settlements.
func (a *App) payouts(c *gin.Context) {
	ctx := c.Request.Context()
	var co Company
	if err := a.readCompany(ctx, tenant(c), &co); err != nil {
		dbError(c, err)
		return
	}
	g, err := a.gateway(ctx, "root")
	if err != nil {
		dbError(c, err)
		return
	}
	due, n, err := a.dueOf(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	splits, settlements := []PaySplit{}, []Settlement{}
	cur, err := a.db.Collection("pay_splits").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(200))
	if err == nil {
		err = cur.All(ctx, &splits)
	}
	if err == nil {
		cur, err = a.db.Collection("pay_settlements").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(50))
	}
	if err == nil {
		err = cur.All(ctx, &settlements)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	method, to := payoutTo(co)
	ok(c, 200, "Payments", gin.H{"online": g.Set, "sandbox": g.Set && !g.Live, "feeBps": min(max(g.FeeBps, 0), maxFeeBps), "bank": co.Bank, "upi": co.UPI, "payout": gin.H{"method": method, "to": to},
		"duePaise": due, "dueCount": n, "splits": splits, "settlements": settlements})
}

// ----- root: master console → Plans → Payments → Settlements -----

// rootSettlements: GET /api/root/settlements, every business with shares due (where they go), and the latest
// payments and settlements of all.
func (a *App) rootSettlements(c *gin.Context) {
	ctx := c.Request.Context()
	cur, err := a.db.Collection("pay_splits").Aggregate(ctx, bson.A{
		bson.M{"$match": bson.M{"st": "due"}},
		bson.M{"$group": bson.M{"_id": "$tid", "net": bson.M{"$sum": "$net"}, "amt": bson.M{"$sum": "$amt"}, "fee": bson.M{"$sum": "$fee"}, "n": bson.M{"$sum": 1}, "first": bson.M{"$min": "$at"}}},
		bson.M{"$sort": bson.M{"first": 1}},
	})
	if err != nil {
		dbError(c, err)
		return
	}
	var sums []struct {
		TenantID string    `bson:"_id"`
		Net      int64     `bson:"net"`
		Amount   int64     `bson:"amt"`
		Fee      int64     `bson:"fee"`
		N        int       `bson:"n"`
		First    time.Time `bson:"first"`
	}
	if err = cur.All(ctx, &sums); err != nil {
		dbError(c, err)
		return
	}
	due := []gin.H{}
	for _, s := range sums {
		var co Company
		_ = a.readCompany(ctx, s.TenantID, &co)
		method, to := payoutTo(co)
		due = append(due, gin.H{"tid": s.TenantID, "company": co.Name, "phone": co.Phone, "netPaise": s.Net, "amountPaise": s.Amount, "feePaise": s.Fee, "count": s.N, "since": s.First, "method": method, "to": to, "upi": co.UPI, "bank": co.Bank})
	}
	splits, settlements := []PaySplit{}, []Settlement{}
	cur, err = a.db.Collection("pay_splits").Find(ctx, bson.M{}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(200))
	if err == nil {
		err = cur.All(ctx, &splits)
	}
	if err == nil {
		cur, err = a.db.Collection("pay_settlements").Find(ctx, bson.M{}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(100))
	}
	if err == nil {
		err = cur.All(ctx, &settlements)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, fmt.Sprintf("%d businesses to pay", len(due)), gin.H{"due": due, "splits": splits, "settlements": settlements, "feeBps": a.feeBps(ctx)})
}

// settle: POST /api/root/settlements/:tid {ref, amountPaise}: root paid a business its due shares and gives the
// transfer's reference. amountPaise is what root saw due; if more came in meanwhile, root is asked to check again. The
// business is in the path: a body never names a company (guard.go ownerKeys).
func (a *App) settle(c *gin.Context) {
	var in struct {
		TenantID    string `json:"-"`
		Ref         string `json:"ref"`
		AmountPaise int64  `json:"amountPaise"`
	}
	in.TenantID = c.Param("tid")
	if c.ShouldBindJSON(&in) != nil || in.TenantID == "" || len(in.TenantID) > 64 || !refWord.MatchString(strings.TrimSpace(in.Ref)) {
		fail(c, 400, "Enter the transfer's reference (UTR or UPI reference), 6 to 40 letters and digits")
		return
	}
	ctx := c.Request.Context()
	var co Company
	if err := a.readCompany(ctx, in.TenantID, &co); err != nil {
		fail(c, 404, "This business is not there")
		return
	}
	method, to := payoutTo(co)
	var st Settlement
	err := a.tx(ctx, func(ctx context.Context) error {
		st = Settlement{}
		cur, e := a.db.Collection("pay_splits").Find(ctx, bson.M{"tid": in.TenantID, "st": "due"}, options.Find().SetProjection(bson.M{"_id": 1, "net": 1}))
		if e != nil {
			return e
		}
		var rows []PaySplit
		if e = cur.All(ctx, &rows); e != nil {
			return e
		}
		ids := []string{}
		var total int64
		for _, r := range rows {
			ids, total = append(ids, r.ID), total+r.NetPaise
		}
		if len(ids) == 0 {
			return businessError("Nothing is due to " + co.Name)
		}
		if total != in.AmountPaise {
			return businessError("What is due to " + co.Name + " changed to " + rupees(total) + "; reload and check before marking it paid")
		}
		if total <= 0 {
			return businessError(co.Name + " owes " + rupees(-total) + " in refunds; it comes off its next payments")
		}
		now := time.Now().UTC().Truncate(time.Millisecond)
		st = Settlement{ID: uuid.NewString(), TenantID: in.TenantID, Company: co.Name, AmountPaise: total, Count: len(ids), Method: cmpOr(method, "bank"), To: to, Ref: strings.ToUpper(strings.TrimSpace(in.Ref)), By: actor(c).Name, At: now}
		if _, e = a.db.Collection("pay_settlements").InsertOne(ctx, st); e != nil {
			return e
		}
		_, e = a.db.Collection("pay_splits").UpdateMany(ctx, bson.M{"_id": bson.M{"$in": ids}, "st": "due"}, bson.M{"$set": bson.M{"st": "settled", "stl": st.ID, "stl_at": now}})
		return e
	})
	if err != nil {
		operationError(c, err)
		return
	}
	_ = a.auditChange(ctx, c, "settled online payments", "pay_settlements", st.ID, co.Name+" · "+rupees(st.AmountPaise)+" · "+st.Ref, nil, st)
	a.notice(ctx, in.TenantID, Notice{Kind: noticePayout, Text: "AnnexOne paid you "+rupees(st.AmountPaise)+" for "+fmt.Sprint(st.Count)+" online payments (reference "+st.Ref+")", Link: "/settings?tab=payments", From: "AnnexOne", Ref: st.Ref}, false)
	ok(c, 200, rupees(st.AmountPaise)+" paid to "+co.Name, st)
}
