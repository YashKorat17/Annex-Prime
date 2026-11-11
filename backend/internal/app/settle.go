package app

import (
	"cmp"
	"context"
	"fmt"
	"maps"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// settleKinds are the documents settling closes, by the kind of party: those that moved its balance.
var settleKinds = map[string][]string{"customers": {"invoices", "payments"}, "employees": {"works", "wages"}}

// canSettle: settling changes the party and closes its documents, so it needs the right to write them all.
func canSettle(c *gin.Context, kind string) bool {
	for _, k := range append([]string{kind}, settleKinds[kind]...) {
		if !requireWrite(c, k) {
			return false
		}
	}
	return true
}

// settleParty closes a party's account: its closing amount and fine become the opening ones, and the
// documents behind them are marked is_settle, which leaves them out of every list, search and edit.
// Nothing is removed: they stay in their collections, so in every backup, and are read through a record in
// settlements, a collection only the handlers here read. Stock and metal stock do not move.
func (a *App) settleParty(c *gin.Context) {
	kind := c.Param("kind")
	docs, known := settleKinds[kind]
	if !known {
		fail(c, 404, "Unsupported action")
		return
	}
	if !canSettle(c, kind) {
		return
	}
	var s Record
	var closed []Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		party, e := a.getRecord(ctx, tenant(c), kind, c.Param("id"))
		if e != nil {
			return e
		}
		// Drafts have moved nothing, so they stay open.
		open := bson.M{"tid": tenant(c), "cus_id": party.ID, "status": bson.M{"$ne": "draft"}, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}
		closed = []Record{} // a retried transaction starts again
		for _, doc := range docs {
			rows, e := a.findRecords(ctx, doc, open, options.Find().SetProjection(bson.M{"_id": 1}))
			if e != nil {
				return e
			}
			closed = append(closed, rows...)
		}
		// What a customer's processes charged them (works, see chargeWork) closes with their bills.
		charged := bson.M{"tid": tenant(c), "prc_cus": party.ID, "prc_c_amt": bson.M{"$gt": 0}, "prc_c_stl": bson.M{"$exists": false}, "is_delete": bson.M{"$ne": true}}
		var charges int64
		if kind == "customers" {
			if charges, e = a.col("works").CountDocuments(ctx, charged); e != nil {
				return e
			}
		}
		if len(closed) == 0 && charges == 0 {
			return businessError("Nothing to settle: no " + strings.Join(docs, " or ") + " since the last settlement")
		}
		now := time.Now().UTC().Truncate(time.Millisecond)
		s = Record{ID: uuid.NewString(), TenantID: tenant(c), Kind: "settlements", Type: kind, CustomerID: party.ID, CustomerName: party.Name, Status: "completed", Date: now.In(time.FixedZone("IST", 19800)).Format("2006-01-02"), SettledDocs: int64(len(closed)) + charges, CreatedAt: now, UpdatedAt: now,
			OpeningPaise: party.OpeningPaise, OpeningFineGoldMg: party.OpeningFineGoldMg, OpeningFineSilverMg: party.OpeningFineSilverMg, ClosingPaise: party.ClosingPaise, ClosingFineGoldMg: party.ClosingFineGoldMg, ClosingFineSilverMg: party.ClosingFineSilverMg,
			OpeningFine: party.OpeningFine, ClosingFine: party.ClosingFine, OpeningAmounts: party.OpeningAmounts, ClosingAmounts: party.ClosingAmounts}
		s.Code = "STL-" + strings.ToUpper(s.ID[:8])
		if e = a.saveRecord(ctx, s); e != nil {
			return e
		}
		for _, doc := range docs {
			if _, e = a.col(doc).UpdateMany(ctx, open, bson.M{"$set": bson.M{"is_settle": true, "stl_id": s.ID, "u_at": now}}); e != nil {
				return e
			}
		}
		if charges > 0 {
			if _, e = a.col("works").UpdateMany(ctx, charged, bson.M{"$set": bson.M{"prc_c_stl": s.ID, "u_at": now}}); e != nil {
				return e
			}
		}
		after := party
		after.OpeningPaise, after.OpeningFineGoldMg, after.OpeningFineSilverMg, after.OpeningFine, after.OpeningAmounts, after.UpdatedAt = party.ClosingPaise, party.ClosingFineGoldMg, party.ClosingFineSilverMg, maps.Clone(party.ClosingFine), nonZero(party.ClosingAmounts), now
		if _, e = a.col(kind).UpdateOne(ctx, bson.M{"_id": party.ID, "tid": tenant(c)}, setFields(bson.M{"op_amt": after.OpeningPaise, "op_fg": after.OpeningFineGoldMg, "op_fs": after.OpeningFineSilverMg, "op_fx": nonZero(after.OpeningFine), "op_ax": after.OpeningAmounts, "u_at": now})); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "settled "+kind, kind, party.ID, fmt.Sprintf("%s · %d closed", s.Code, len(closed)), party, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	for i := range closed {
		closed[i].IsSettle = true
	}
	a.indexRecords(closed...)
	ok(c, 200, fmt.Sprintf("%s settled: %d closed. The closing balance is now the opening balance.", s.CustomerName, len(closed)), s)
}

// listSettlements lists the settlements of customers or of employees, or of one party, newest first.
func (a *App) listSettlements(c *gin.Context) {
	if !requireRead(c, c.Query("type")) {
		return
	}
	limit, good := listLimit(c, 500)
	if !good {
		return
	}
	filter := bson.M{"tid": tenant(c), "type": c.Query("type"), "is_delete": bson.M{"$ne": true}}
	if party := c.Query("party"); party != "" {
		filter["cus_id"] = party
	}
	rows, err := a.findRecords(c.Request.Context(), "settlements", filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}, {Key: "_id", Value: 1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	a.withNames(c.Request.Context(), rows)
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d settlements", len(rows)), "data": rows})
}

// settlement finds one settlement; a deleted one was undone.
func (a *App) settlement(ctx context.Context, tid, id string) (Record, error) {
	s, err := a.findRecord(ctx, "settlements", bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}})
	return a.named(ctx, s), err
}

// getSettlement returns a settlement with its party and the documents it closed, for their PDFs.
func (a *App) getSettlement(c *gin.Context) {
	ctx := c.Request.Context()
	s, err := a.settlement(ctx, tenant(c), c.Param("id"))
	if err != nil {
		dbError(c, err)
		return
	}
	if !requireRead(c, s.Type) {
		return
	}
	party, err := a.getRecord(ctx, tenant(c), s.Type, s.CustomerID)
	if err != nil {
		dbError(c, err)
		return
	}
	docs := []Record{}
	for _, kind := range settleKinds[s.Type] {
		rows, err := a.findRecords(ctx, kind, bson.M{"tid": tenant(c), "stl_id": s.ID})
		if err != nil {
			dbError(c, err)
			return
		}
		docs = append(docs, rows...)
	}
	slices.SortFunc(docs, func(x, y Record) int {
		return cmp.Or(cmp.Compare(x.Date, y.Date), x.CreatedAt.Compare(y.CreatedAt), cmp.Compare(x.ID, y.ID))
	})
	a.withNames(ctx, docs)
	ok(c, 200, s.Code, gin.H{"settlement": s, "party": party, "docs": docs})
}

// undoSettlement reopens a party's latest settlement: its documents show again and can be edited, and the
// opening balance moves back by what they moved it. The closing balance never changed, so documents
// made since stay right.
func (a *App) undoSettlement(c *gin.Context) {
	s, err := a.settlement(c.Request.Context(), tenant(c), c.Param("id"))
	if err != nil {
		dbError(c, err)
		return
	}
	if !canSettle(c, s.Type) {
		return
	}
	var back []Record
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		s, e := a.settlement(ctx, tenant(c), c.Param("id"))
		if e != nil {
			return e
		}
		newer, e := a.col("settlements").CountDocuments(ctx, bson.M{"tid": tenant(c), "cus_id": s.CustomerID, "is_delete": bson.M{"$ne": true}, "c_at": bson.M{"$gt": s.CreatedAt}})
		if e != nil {
			return e
		}
		if newer > 0 {
			return businessError("Undo the newer settlement of " + s.CustomerName + " first")
		}
		party, e := a.getRecord(ctx, tenant(c), s.Type, s.CustomerID)
		if e != nil {
			return e
		}
		back = []Record{} // a retried transaction starts again
		now := time.Now().UTC().Truncate(time.Millisecond)
		for _, kind := range settleKinds[s.Type] {
			rows, e := a.findRecords(ctx, kind, bson.M{"tid": tenant(c), "stl_id": s.ID})
			if e != nil {
				return e
			}
			back = append(back, rows...)
			if _, e = a.col(kind).UpdateMany(ctx, bson.M{"tid": tenant(c), "stl_id": s.ID}, bson.M{"$set": bson.M{"u_at": now}, "$unset": bson.M{"is_settle": "", "stl_id": ""}}); e != nil {
				return e
			}
		}
		if s.Type == "customers" {
			if _, e = a.col("works").UpdateMany(ctx, bson.M{"tid": tenant(c), "prc_c_stl": s.ID}, bson.M{"$set": bson.M{"u_at": now}, "$unset": bson.M{"prc_c_stl": ""}}); e != nil {
				return e
			}
		}
		after := party
		after.OpeningPaise -= s.ClosingPaise - s.OpeningPaise
		after.OpeningFineGoldMg -= s.ClosingFineGoldMg - s.OpeningFineGoldMg
		after.OpeningFineSilverMg -= s.ClosingFineSilverMg - s.OpeningFineSilverMg
		after.OpeningFine = maps.Clone(party.OpeningFine)
		for m := range joinKeys(s.OpeningFine, s.ClosingFine) {
			if after.OpeningFine == nil {
				after.OpeningFine = map[string]int64{}
			}
			after.OpeningFine[m] -= s.ClosingFine[m] - s.OpeningFine[m]
		}
		amounts := maps.Clone(party.OpeningAmounts)
		for m := range joinKeys(s.OpeningAmounts, s.ClosingAmounts) {
			if amounts == nil {
				amounts = map[string]int64{}
			}
			amounts[m] -= s.ClosingAmounts[m] - s.OpeningAmounts[m]
		}
		after.OpeningAmounts = nonZero(amounts)
		after.UpdatedAt = now
		if _, e = a.col(s.Type).UpdateOne(ctx, bson.M{"_id": party.ID, "tid": tenant(c)}, setFields(bson.M{"op_amt": after.OpeningPaise, "op_fg": after.OpeningFineGoldMg, "op_fs": after.OpeningFineSilverMg, "op_fx": nonZero(after.OpeningFine), "op_ax": after.OpeningAmounts, "u_at": now})); e != nil {
			return e
		}
		if _, e = a.col("settlements").UpdateOne(ctx, bson.M{"_id": s.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now, "d_by": actor(c).ID, "u_at": now}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "undid settlement", s.Type, party.ID, fmt.Sprintf("%s · %d reopened", s.Code, len(back)), party, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	for i := range back {
		back[i].IsSettle, back[i].SettleID = false, ""
	}
	a.indexRecords(back...)
	ok(c, 200, "Settlement "+s.Code+" undone; its documents are back", nil)
}
