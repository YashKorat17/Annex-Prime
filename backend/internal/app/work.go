package app

import (
	"context"
	"strings"

	"github.com/gin-gonic/gin"
)

// workTemplates are the types of work: each works out an entry from what was typed in. A new template is
// one more entry here and in the frontend's workTemplates, which says which fields its form and tables show.
var workTemplates = map[string]func(r *Record) error{"weight": weightWork}

// weightWork: net weight = weight − return weight; amount = net weight × rate per gram.
func weightWork(r *Record) error {
	if r.WeightMg < 1 || r.ReturnMg < 0 || r.ReturnMg > r.WeightMg {
		return businessError("Enter a weight, and a return weight of no more than that")
	}
	r.NetMg = r.WeightMg - r.ReturnMg
	if r.RatePaise > 0 && r.NetMg > maxMoney*1000/r.RatePaise {
		return businessError("The amount is outside the supported range")
	}
	r.AmountPaise = (r.NetMg*r.RatePaise + 500) / 1000
	return nil
}

// priceWork fills a work entry from its template; the API always works out net weight and amount itself.
func priceWork(r *Record) error {
	price, ok := workTemplates[r.Type]
	if !ok {
		return businessError("Choose a work template")
	}
	return price(r)
}

// postWork applies a work entry or a work payment to the employee's closing amount, or reverses it (dir −1).
// As with customers, negative means we owe them: work adds to what we owe, a payment takes off it.
func (a *App) postWork(ctx context.Context, c *gin.Context, r Record, dir int64) (*PartyBalance, error) {
	label := " · "
	if dir < 0 {
		label = " reversed · "
	}
	return a.postParty(ctx, c, "employees", r.CustomerID, r.Code+label+strings.ToLower(singular[r.Kind]), "", map[string]int64{"works": -1, "wages": 1}[r.Kind]*dir*r.AmountPaise, 0, 0)
}
