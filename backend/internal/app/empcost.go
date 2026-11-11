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

// Employee cost estimator: the product marginer's twin for the people who make the products. An estimate says what one
// employee costs the company in a month (salary, food, room, a yearly bonus, a daily allowance…) and what work they
// give in a day (Polish 400 g, Filing 60 pieces…), so each gram, piece or hour of their work has a cost, and at the rate
// the company charges for it, a profit. The app sets it beside what the employee's work entries actually did.

var (
	costPers    = []string{"month", "year", "day"}
	outputUnits = []string{"grams", "pieces", "hours"}
)

// cleanEmployeeCosts checks an employee's estimates and makes exactly one of them primary. A template that is not the
// company's is dropped from its line.
func cleanEmployeeCosts(in []EmployeeCost, templates []WorkTemplate) ([]EmployeeCost, error) {
	if len(in) > 10 {
		return nil, businessError("An employee can hold up to 10 cost estimates")
	}
	primary := slices.IndexFunc(in, func(e EmployeeCost) bool { return e.Primary })
	for i := range in {
		e := &in[i]
		if _, err := uuid.Parse(e.ID); err != nil {
			e.ID = uuid.NewString()
		}
		e.Primary = i == max(primary, 0)
		if e.Name = strings.Join(strings.Fields(e.Name), " "); e.Name == "" {
			e.Name = fmt.Sprintf("Version %d", i+1)
		}
		if len(e.Name) > 80 || len(e.Notes) > 2000 || len(e.Costs) > 40 || len(e.Outputs) > 40 {
			return nil, businessError("An estimate holds up to 40 costs and 40 works, a name of up to 80 characters and notes of up to 2000")
		}
		if e.Days < 1 || e.Days > 31 || e.Minutes < 30 || e.Minutes > 24*60 {
			return nil, businessError("Working days are 1–31 a month and working hours ½–24 a day")
		}
		for k := range e.Costs {
			l := &e.Costs[k]
			if _, err := uuid.Parse(l.ID); err != nil {
				l.ID = uuid.NewString()
			}
			l.Name = strings.Join(strings.Fields(l.Name), " ")
			if !slices.Contains(costPers, l.Per) {
				l.Per = "month"
			}
			if len(l.Name) > 80 || l.AmountPaise < 0 || l.AmountPaise > maxMoney {
				return nil, businessError("A cost's name is up to 80 characters and its amount cannot be negative")
			}
		}
		for k := range e.Outputs {
			o := &e.Outputs[k]
			if _, err := uuid.Parse(o.ID); err != nil {
				o.ID = uuid.NewString()
			}
			o.Name = strings.Join(strings.Fields(o.Name), " ")
			if !slices.Contains(outputUnits, o.Unit) {
				o.Unit = "grams"
			}
			if o.TemplateID != "" && !slices.ContainsFunc(templates, func(t WorkTemplate) bool { return t.ID == o.TemplateID }) {
				o.TemplateID = ""
			}
			if len(o.Name) > 80 || o.Qty < 0 || o.Qty > maxWeight || o.ShareBps < 0 || o.ShareBps > 10000 || o.PayPaise < 0 || o.PayPaise > maxMoney || o.ChargePaise < 0 || o.ChargePaise > maxMoney {
				return nil, businessError("A work's quantity, share of time (0–100%), pay or charge is outside the supported range")
			}
		}
		var share int64
		for _, o := range e.Outputs {
			share += o.ShareBps
		}
		if share > 10000 {
			return nil, businessError("The works of " + e.Name + " take more than 100% of the working time")
		}
	}
	return in, nil
}

// saveEmployeeCosts replaces an employee's cost estimates: PUT /records/employees/:id/costs {costs}. Only this writes
// them, so the employee form never undoes one. An estimate keeps its updated time unless something in it changed.
func (a *App) saveEmployeeCosts(c *gin.Context) {
	if c.Param("kind") != "employees" {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireWrite(c, "employees") {
		return
	}
	var in struct {
		Costs []EmployeeCost `json:"costs"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid cost estimates", err)
		return
	}
	var after Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var company Company
		if e := a.readCompany(ctx, tenant(c), &company); e != nil {
			return e
		}
		list, e := cleanEmployeeCosts(slices.Clone(in.Costs), company.WorkTemplates)
		if e != nil {
			return e
		}
		before, e := a.getRecord(ctx, tenant(c), "employees", c.Param("id"))
		if e != nil {
			return e
		}
		now := time.Now().UTC().Truncate(time.Millisecond)
		for i := range list {
			list[i].UpdatedAt = now
			if j := slices.IndexFunc(before.EmployeeCosts, func(x EmployeeCost) bool { return x.ID == list[i].ID }); j >= 0 {
				was, is := before.EmployeeCosts[j], list[i]
				was.UpdatedAt, is.UpdatedAt = time.Time{}, time.Time{}
				if reflect.DeepEqual(was, is) {
					list[i].UpdatedAt = before.EmployeeCosts[j].UpdatedAt
				}
			}
		}
		after = before
		after.EmployeeCosts, after.UpdatedAt = list, now
		if _, e = a.col("employees").UpdateOne(ctx, bson.M{"_id": before.ID, "tid": tenant(c)}, setFields(bson.M{"e_cst": list, "u_at": now})); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated cost estimates", "employees", before.ID, before.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Cost estimates saved", after)
}
