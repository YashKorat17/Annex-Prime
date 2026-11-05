package app

import (
	"context"
	"fmt"
	"slices"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// rackQtys: what a rack counts. Blank is the metal's own way: weight on a precious metal's rack, weight and
// pieces on an imitation metal's.
var rackQtys = []string{"", "weight", "piece", "both"}

// rackHolds says whether a rack counts weight and whether it counts pieces (Record.RackQty). A precious
// metal's pieces on a rack are the rack's own count: its product stock is weight at a touch, so they move no
// stock; an imitation metal's pieces are stock.
func rackHolds(r Record, imitation bool) (weight, pieces bool) {
	switch r.RackQty {
	case "weight":
		return true, false
	case "piece":
		return false, true
	case "both":
		return true, true
	}
	return true, imitation
}

// rackQtyWords names what a rack counts, for messages.
func rackQtyWords(weight, pieces bool) string {
	switch {
	case weight && pieces:
		return "weight and pieces"
	case pieces:
		return "pieces"
	}
	return "weight"
}

// rackRules holds a rack's lines to what it counts: what it does not count is dropped, and each line needs
// what it does. Weight and pieces together need either, as an imitation metal's rack always did.
func rackRules(r *Record, imitation bool) error {
	if !slices.Contains(rackQtys, r.RackQty) {
		return businessError("Choose what the rack counts: weight, pieces, or weight and pieces")
	}
	weight, pieces := rackHolds(*r, imitation)
	for i := range r.RackItems {
		item := &r.RackItems[i]
		if !weight {
			item.WeightMg = 0
		}
		if !pieces {
			item.Pieces = 0
		}
		switch {
		case weight && !pieces && item.WeightMg < 1:
			return businessError("Each rack line needs a weight")
		case pieces && !weight && item.Pieces < 1:
			return businessError("Each rack line needs a number of pieces")
		case item.WeightMg+item.Pieces < 1:
			return businessError("Each rack line needs a weight or pieces")
		}
	}
	return nil
}

// rackQtyChange refuses to make a rack stop counting what it holds: weight dropped from its lines would leave
// product stock, which a change of what the rack counts must not do. Take it off the rack first.
func rackQtyChange(before Record, next string, imitation bool) error {
	after := before
	after.RackQty = next
	weight, pieces := rackHolds(after, imitation)
	var mg, pcs int64
	for _, i := range before.RackItems {
		mg, pcs = mg+i.WeightMg, pcs+i.Pieces
	}
	if (mg > 0 && !weight) || (pcs > 0 && !pieces) {
		return businessError(fmt.Sprintf("Rack %s holds %s; take it off the rack before it counts %s only", before.Name, qtyLabel(mg, pcs), rackQtyWords(weight, pieces)))
	}
	return nil
}

// sellBoxes removes the boxes a stock-out bill emptied: a box is sold whole, so once its last line is billed it
// is gone (soft deleted), marked with the bill (SoldIn) so that reversing the bill brings it back.
func (a *App) sellBoxes(ctx context.Context, c *gin.Context, bill Record) error {
	seen := []string{}
	for _, l := range bill.Lines {
		if l.RackID == "" || slices.Contains(seen, l.RackID) {
			continue
		}
		seen = append(seen, l.RackID)
		box, e := a.getRecord(ctx, tenant(c), "racks", l.RackID)
		if e != nil || !box.Box || len(box.RackItems) > 0 {
			continue
		}
		before, now := box, time.Now().UTC()
		box.IsDelete, box.DeletedAt, box.DeletedBy, box.SoldIn, box.UpdatedAt = true, &now, actor(c).ID, bill.ID, now
		if _, e = a.db.Collection("records").UpdateOne(ctx, bson.M{"_id": box.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now, "d_by": actor(c).ID, "sold": bill.ID, "u_at": now}}); e != nil {
			return e
		}
		if e = a.auditChange(ctx, c, "sold box", "racks", box.ID, "Box "+box.Name+" sold on "+bill.Code+" and removed", before, box); e != nil {
			return e
		}
	}
	return nil
}

// reviveBox brings back a box that a bill emptied and removed, as that bill is reversed (edited or deleted),
// so its lines go back into it. Any other missing rack stays missing.
func (a *App) reviveBox(ctx context.Context, c *gin.Context, rackID string, bill Record) (Record, error) {
	var box Record
	if err := a.db.Collection("records").FindOne(ctx, bson.M{"_id": rackID, "tid": tenant(c), "kind": "racks", "is_delete": true, "sold": bill.ID}).Decode(&box); err != nil {
		return box, err
	}
	before, now := box, time.Now().UTC()
	box.IsDelete, box.DeletedAt, box.DeletedBy, box.SoldIn, box.UpdatedAt = false, nil, "", "", now
	if _, err := a.db.Collection("records").UpdateOne(ctx, bson.M{"_id": box.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": false, "u_at": now}, "$unset": bson.M{"d_at": "", "d_by": "", "sold": ""}}); err != nil {
		return box, err
	}
	return box, a.auditChange(ctx, c, "box back", "racks", box.ID, "Box "+box.Name+" is back: "+bill.Code+", which sold it, was reversed", before, box)
}
