package app

import (
	"context"
	"errors"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
)

// Accepting what arrives on AES. The business an invoice, payment or order reached accepts it: with a click, or with
// a signature (Settings → Annex Ecosystem → Accepting invoices you receive), the person's saved one or one drawn on
// the pad there and then. Once accepted, the sender cannot change or delete it, and taking the acceptance back takes
// both businesses: one asks (the buyer or the sender), the other approves, or either calls the asking off.

// AESAcceptance is who accepted, when and how, and an open request to take it back.
type AESAcceptance struct {
	At     time.Time `bson:"at" json:"at"`
	By     string    `bson:"by" json:"-"`
	ByName string    `bson:"by_n,omitempty" json:"byName"`
	// Sign is the signature image the acceptance was signed with; blank when it took a click.
	Sign string `bson:"sign,omitempty" json:"sign,omitempty"`
	// Undo: the business that asked to take the acceptance back (its company ID), who and when; blank while none asked.
	UndoBy     string     `bson:"undo_by,omitempty" json:"undoBy,omitempty"`
	UndoByName string     `bson:"undo_n,omitempty" json:"undoByName,omitempty"`
	UndoAt     *time.Time `bson:"undo_at,omitempty" json:"undoAt,omitempty"`
}

// aesRecord finds a record that one side of AES may act on: the sender's own (tid), or one sent to this company
// (aes_to). mine says which side the company is on.
func (a *App) aesRecord(ctx context.Context, tid, id string) (r Record, mine bool, err error) {
	for _, kind := range aesKinds {
		err = a.col(kind).FindOne(ctx, bson.M{"_id": id, "is_delete": bson.M{"$ne": true}, "$or": bson.A{bson.M{"tid": tid}, bson.M{"aes_to": tid}}}).Decode(&r)
		if errors.Is(err, mongo.ErrNoDocuments) {
			continue
		}
		if err != nil {
			return r, false, err
		}
		r.Kind = kind // records do not store their kind; their collection is it
		if r.AESTo == "" {
			return r, false, businessError("This was not sent on AES")
		}
		return r, r.TenantID == tid, nil
	}
	return r, false, businessError("This was withdrawn by the business that sent it")
}

// acceptAES: POST /aes/accept/:id {sign}: the receiving business accepts. A business that accepts with a signature
// sends the signature image (one of its own: the person's saved one, or one just drawn and uploaded).
func (a *App) acceptAES(c *gin.Context) {
	if !requireWrite(c, "invoices") {
		return
	}
	var in struct {
		Sign string `json:"sign"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid acceptance", err)
		return
	}
	ctx, tid, u := c.Request.Context(), tenant(c), actor(c)
	r, mine, err := a.aesRecord(ctx, tid, c.Param("id"))
	if err != nil {
		operationError(c, err)
		return
	}
	if mine || r.AESTo != tid {
		fail(c, 403, "Only the business it was sent to accepts it")
		return
	}
	if r.AESAccept != nil {
		fail(c, 409, "Already accepted by "+r.AESAccept.ByName)
		return
	}
	set, err := a.settingsFor(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	if set.AESAccept == "sign" && in.Sign == "" {
		fail(c, 400, "Sign to accept: your business accepts with a signature")
		return
	}
	if in.Sign != "" {
		if err := a.validImages(ctx, tid, []string{in.Sign}); err != nil {
			operationError(c, err)
			return
		}
	}
	acc := AESAcceptance{At: time.Now().UTC().Truncate(time.Millisecond), By: u.ID, ByName: u.Name, Sign: in.Sign}
	res, err := a.col(r.Kind).UpdateOne(ctx, bson.M{"_id": r.ID, "aes_to": tid, "aes_accept": bson.M{"$exists": false}}, bson.M{"$set": bson.M{"aes_accept": acc}})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.ModifiedCount != 1 {
		fail(c, 409, "It changed meanwhile; reload and try again")
		return
	}
	a.acceptNotice(ctx, r, tid, u.Name+" accepted "+r.Code+map[bool]string{true: " with a signature", false: ""}[in.Sign != ""])
	_ = a.auditChange(ctx, c, "accepted on AES", r.Kind, r.ID, r.Code, nil, acc)
	r.AESAccept = &acc
	ok(c, 200, "Accepted "+r.Code, acc)
}

// unacceptAES: POST /aes/unaccept/:id: either business asks to take the acceptance back; the other business's same
// call approves the asking, and the acceptance goes.
func (a *App) unacceptAES(c *gin.Context) {
	if !requireWrite(c, "invoices") {
		return
	}
	ctx, tid, u := c.Request.Context(), tenant(c), actor(c)
	r, _, err := a.aesRecord(ctx, tid, c.Param("id"))
	if err != nil {
		operationError(c, err)
		return
	}
	acc := r.AESAccept
	if acc == nil {
		fail(c, 409, r.Code+" is not accepted")
		return
	}
	switch {
	case acc.UndoBy == tid:
		fail(c, 409, "You asked already: the other business approves it")
		return
	case acc.UndoBy == "":
		now := time.Now().UTC().Truncate(time.Millisecond)
		if _, err := a.col(r.Kind).UpdateOne(ctx, bson.M{"_id": r.ID, "aes_accept.undo_by": bson.M{"$exists": false}}, bson.M{"$set": bson.M{"aes_accept.undo_by": tid, "aes_accept.undo_n": u.Name, "aes_accept.undo_at": now}}); err != nil {
			dbError(c, err)
			return
		}
		a.acceptNotice(ctx, r, tid, u.Name+" asks to take back the acceptance of "+r.Code+": approve it on AES")
		_ = a.auditChange(ctx, c, "asked to take back an AES acceptance", r.Kind, r.ID, r.Code, nil, nil)
		ok(c, 200, "Asked: the other business approves it to take the acceptance back", nil)
	default:
		// The other side asked; this one approves.
		if _, err := a.col(r.Kind).UpdateOne(ctx, bson.M{"_id": r.ID, "aes_accept.undo_by": acc.UndoBy}, bson.M{"$unset": bson.M{"aes_accept": ""}}); err != nil {
			dbError(c, err)
			return
		}
		a.acceptNotice(ctx, r, tid, u.Name+" approved: "+r.Code+" is no longer accepted")
		_ = a.auditChange(ctx, c, "took back an AES acceptance", r.Kind, r.ID, r.Code, acc, nil)
		ok(c, 200, r.Code+" is no longer accepted", nil)
	}
}

// keepAccepted: DELETE /aes/unaccept/:id: the asking business calls its asking off, or the other one declines it.
func (a *App) keepAccepted(c *gin.Context) {
	if !requireWrite(c, "invoices") {
		return
	}
	ctx, tid, u := c.Request.Context(), tenant(c), actor(c)
	r, _, err := a.aesRecord(ctx, tid, c.Param("id"))
	if err != nil {
		operationError(c, err)
		return
	}
	if r.AESAccept == nil || r.AESAccept.UndoBy == "" {
		fail(c, 409, "Nobody asked to take it back")
		return
	}
	if _, err := a.col(r.Kind).UpdateOne(ctx, bson.M{"_id": r.ID}, bson.M{"$unset": bson.M{"aes_accept.undo_by": "", "aes_accept.undo_n": "", "aes_accept.undo_at": ""}}); err != nil {
		dbError(c, err)
		return
	}
	if r.AESAccept.UndoBy != tid {
		a.acceptNotice(ctx, r, tid, u.Name+" kept "+r.Code+" accepted")
	}
	ok(c, 200, r.Code+" stays accepted", nil)
}

// acceptNotice tells the other business, and both pages reload the record.
func (a *App) acceptNotice(ctx context.Context, r Record, from, text string) {
	other := r.AESTo
	if from == r.AESTo {
		other = r.TenantID
	}
	link := "/aes/" + r.ID
	if other == r.TenantID {
		link = "/" + r.Kind + "/" + r.ID
	}
	a.notice(ctx, other, Notice{Kind: noticeAES, Text: text, Link: link, Ref: r.Code}, false)
	a.changed(r.TenantID, "records", "")
	a.changed(r.AESTo, "records", "")
}

// aesLocked refuses a change to a record the receiving business accepted.
func aesLocked(r Record) error {
	if r.AESAccept != nil {
		return businessError(r.Code + " is accepted by the business it was sent to on AES: take the acceptance back first (both businesses agree)")
	}
	return nil
}

// saveSignature: PUT /auth/signature {image}: the person's own signature, an image of the company (blank removes it).
func (a *App) saveSignature(c *gin.Context) {
	var in struct {
		Image string `json:"image"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid signature", err)
		return
	}
	ctx, u := c.Request.Context(), actor(c)
	if in.Image != "" {
		if err := a.validImages(ctx, tenant(c), []string{in.Image}); err != nil {
			operationError(c, err)
			return
		}
	}
	change := bson.M{"$set": bson.M{"sign": in.Image}}
	if in.Image == "" {
		change = bson.M{"$unset": bson.M{"sign": ""}}
	}
	if _, err := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, change); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, map[bool]string{true: "Your signature is saved", false: "Your signature is removed"}[in.Image != ""], gin.H{"signature": in.Image})
}
