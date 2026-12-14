package app

import (
	"context"
	"fmt"
	"reflect"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

var marginUnits = []string{"grams", "kgs", "pieces", "unit"}

// cleanMarginers checks a product's cost estimates and makes exactly one of them primary.
func cleanMarginers(in []Marginer) ([]Marginer, error) {
	if len(in) > 20 {
		return nil, businessError("A product can hold up to 20 estimates")
	}
	primary := slices.IndexFunc(in, func(m Marginer) bool { return m.Primary })
	for i := range in {
		m := &in[i]
		if _, err := uuid.Parse(m.ID); err != nil {
			m.ID = uuid.NewString()
		}
		m.Primary = i == max(primary, 0)
		m.Name = strings.Join(strings.Fields(m.Name), " ")
		if m.Name == "" {
			m.Name = fmt.Sprintf("Version %d", i+1)
		}
		if len(m.Name) > 80 || len(m.Notes) > 2000 || len(m.Groups) > 20 {
			return nil, businessError("An estimate's name, notes or groups are too long")
		}
		if m.MaterialPaise < 0 || m.MaterialPaise > maxMoney || m.OtherPaise < 0 || m.OtherPaise > maxMoney || m.CashBps < 0 || m.CashBps > 100000 || m.DebitBps < 0 || m.DebitBps > 100000 || m.GSTBps < 0 || m.GSTBps > 10000 || m.PiecesPerKg < 0 || m.PiecesPerKg > 10000000 {
			return nil, businessError("Costs, margins (0–1000%), GST (0–100%) and pieces per kg are outside the supported range")
		}
		for g := range m.Groups {
			grp := &m.Groups[g]
			if _, err := uuid.Parse(grp.ID); err != nil {
				grp.ID = uuid.NewString()
			}
			if grp.Name = titleWords(grp.Name); grp.Name == "" {
				grp.Name = "Other"
			}
			if len(grp.Name) > 80 || len(grp.Lines) > 100 {
				return nil, businessError("A group's name is up to 80 characters and it holds up to 100 lines")
			}
			for l := range grp.Lines {
				line := &grp.Lines[l]
				if _, err := uuid.Parse(line.ID); err != nil {
					line.ID = uuid.NewString()
				}
				line.Name = strings.Join(strings.Fields(line.Name), " ")
				if line.Kind != "piece" {
					line.Kind, line.Pieces = "weight", 0
				}
				if !slices.Contains(marginUnits, line.Unit) {
					line.Unit = "grams"
				}
				if len(line.Name) > 120 || line.Pieces < 0 || line.Pieces > 10000000 || line.Qty < 0 || line.Qty > maxWeight || line.RatePaise < 0 || line.RatePaise > maxMoney || line.CreditPaise < 0 || line.CreditPaise > maxMoney || line.Days < 0 || line.Days > 3650 {
					return nil, businessError("A cost line's quantity, rate, pieces or days is outside the supported range")
				}
			}
		}
	}
	return in, nil
}

// saveMarginers replaces a product's cost estimates: PUT /records/products/:id/marginers {marginers}.
// Only this writes them, so a product form left open never undoes an estimate. An estimate keeps its
// updated time unless something in it changed.
func (a *App) saveMarginers(c *gin.Context) {
	if c.Param("kind") != "products" {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		Marginers []Marginer `json:"marginers"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid estimates", err)
		return
	}
	list, err := cleanMarginers(in.Marginers)
	if err != nil {
		operationError(c, err)
		return
	}
	unlock := a.lockRecord(c.Param("id"))
	defer unlock()
	var after Record
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		before, e := a.getRecord(ctx, tenant(c), "products", c.Param("id"))
		if e != nil {
			return e
		}
		now := time.Now().UTC().Truncate(time.Millisecond)
		for i := range list {
			list[i].UpdatedAt = now
			if j := slices.IndexFunc(before.Marginers, func(m Marginer) bool { return m.ID == list[i].ID }); j >= 0 {
				was, is := before.Marginers[j], list[i]
				was.UpdatedAt, is.UpdatedAt = time.Time{}, time.Time{}
				if reflect.DeepEqual(was, is) {
					list[i].UpdatedAt = before.Marginers[j].UpdatedAt
				}
			}
		}
		after = before
		after.Marginers, after.UpdatedAt = list, now
		if _, e = a.col("products").UpdateOne(ctx, bson.M{"_id": before.ID, "tid": tenant(c)}, setFields(bson.M{"mgn": list, "u_at": now})); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated cost estimates", "products", before.ID, before.Code, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Cost estimates saved", after)
}
