package app

import (
	"context"
	"maps"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
)

// Affiliate partners. A partner is an employee tagged EmployeeType "affiliate": they show on Employees with that tag
// and are paid (work payments) and settled like any employee, through the same API; there is none of their own.
// A sales bill (an invoice of type sales, retail or sales return, or a retail bill) or a work names the partner who
// brought it (AffiliateID), and the partner earns commission on it:
//   - a bill: AffiliateBps of its value before tax, the partner's default (AffInvoiceBps) unless the bill sets its
//     own; a sales return takes it back;
//   - a work: the partner's rule for the work's template (AffWorks), a percent of the work's amount or a fixed amount.
//
// The commission is the partner's own work entry (kind works, Type "commission", AffSource the bill or work it is
// for), kept in step with its source inside the source's own transaction (syncCommission). So it posts to the
// partner's balance and shows on their page, statement and PDF, and it is paid and settled with their works. Nobody
// edits it by hand: it follows its source. A settled entry stays as it was; when its source changes later, a new
// entry carries the difference.

// affiliateKinds are the documents that can name a partner.
var affiliateKinds = []string{"invoices", "retail", "estimates", "works"}

// commissionType is the Type of a partner's commission entry among works.
const commissionType = "commission"

// affiliateSale: the invoice types a partner earns on; purchases name none.
var affiliateSale = map[string]bool{"sales": true, "retail": true, "sales_return": true}

// pctOf is paise × bps (hundredths of a percent), to the nearest paisa.
func pctOf(paise, bps int64) int64 { return (paise*bps + 5000) / 10000 }

// cleanAffiliate checks an employee's partner settings, and clears them on an employee who is not a partner. A rule
// on a template the company removed goes.
func (a *App) cleanAffiliate(ctx context.Context, tid string, r *Record) error {
	if r.EmployeeType == "self" {
		r.AffInvoiceBps, r.AffWorks = 0, nil
		return nil
	}
	if r.EmployeeType != "affiliate" {
		r.EmployeeType, r.AffInvoiceBps, r.AffWorks = "", 0, nil
		return nil
	}
	if r.AffInvoiceBps < 0 || r.AffInvoiceBps > 10000 {
		return businessError("Invoice commission must be between 0 and 100 percent")
	}
	if len(r.AffWorks) > 50 {
		return businessError("Up to 50 work commissions")
	}
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return err
	}
	rules := []AffRule{}
	for _, rule := range r.AffWorks {
		i := slices.IndexFunc(company.WorkTemplates, func(t WorkTemplate) bool { return t.ID == rule.TemplateID })
		if i < 0 {
			continue
		}
		if slices.ContainsFunc(rules, func(x AffRule) bool { return x.TemplateID == rule.TemplateID }) {
			return businessError(company.WorkTemplates[i].Name + " has two commissions; keep one")
		}
		switch {
		case rule.Mode == "pct" && (rule.Value < 0 || rule.Value > 10000):
			return businessError("The commission on " + company.WorkTemplates[i].Name + " must be between 0 and 100 percent")
		case rule.Mode == "amt" && (rule.Value < 0 || rule.Value > maxMoney):
			return businessError("The commission on " + company.WorkTemplates[i].Name + " is outside the supported range")
		case rule.Mode != "pct" && rule.Mode != "amt":
			return businessError("Choose percent or amount for the commission on " + company.WorkTemplates[i].Name)
		}
		if rule.Value > 0 {
			rules = append(rules, rule)
		}
	}
	r.AffWorks = rules
	return nil
}

// affiliateInUse says whether live bills or works name a partner, which keeps them a partner.
func (a *App) affiliateInUse(ctx context.Context, tid, id string) (bool, error) {
	for _, kind := range affiliateKinds {
		n, err := a.col(kind).CountDocuments(ctx, bson.M{"tid": tid, "aff_id": id, "is_delete": bson.M{"$ne": true}}, options.Count().SetLimit(1))
		if err != nil || n > 0 {
			return n > 0, err
		}
	}
	return false, nil
}

// priceAffiliate checks the partner a bill or work names and works out their commission, signed as the source
// moves their balance (a sales return's is negative: it takes commission back). It clears the partner on a
// document that cannot have one.
func (a *App) priceAffiliate(ctx context.Context, tid string, r *Record) error {
	if r.AffiliateID == "" || !slices.Contains(affiliateKinds, r.Kind) || r.Type == commissionType || (r.Kind == "invoices" && !affiliateSale[typeOf(r.Type)]) {
		r.AffiliateID, r.AffiliateBps, r.AffiliatePaise = "", 0, 0
		return nil
	}
	partner, err := a.getRecord(ctx, tid, "employees", r.AffiliateID)
	if err != nil || partner.EmployeeType != "affiliate" {
		return businessError("Select an affiliate partner from this company")
	}
	if partner.Metal != r.Metal {
		return businessError(partner.Name + " is a partner in " + string(partner.Metal) + "; choose a partner of " + string(r.Metal))
	}
	if r.Kind == "works" {
		if partner.ID == r.CustomerID {
			return businessError(partner.Name + " cannot earn commission on their own work")
		}
		i := slices.IndexFunc(partner.AffWorks, func(x AffRule) bool { return r.TemplateID != "" && x.TemplateID == r.TemplateID })
		if i < 0 {
			return businessError(partner.Name + " has no commission on this work's template; set it on their page first")
		}
		if rule := partner.AffWorks[i]; rule.Mode == "amt" {
			r.AffiliateBps, r.AffiliatePaise = 0, rule.Value
		} else {
			r.AffiliateBps, r.AffiliatePaise = rule.Value, pctOf(r.AmountPaise, rule.Value)
		}
		return nil
	}
	if r.AffiliateBps == 0 {
		r.AffiliateBps = partner.AffInvoiceBps
	}
	if r.AffiliateBps < 1 || r.AffiliateBps > 10000 {
		return businessError("Enter the commission of " + partner.Name + " on this bill: 0.01–100%")
	}
	var value int64 // before tax, after the discount
	for _, l := range r.Lines {
		value += l.AmountPaise - l.DiscountPaise
	}
	r.AffiliatePaise = pctOf(value, r.AffiliateBps)
	if r.Kind == "invoices" && invoiceSign[typeOf(r.Type)] < 0 {
		r.AffiliatePaise = -r.AffiliatePaise
	}
	return nil
}

// commissionName names a partner's commission entry by its source.
func commissionName(src Record) string { return "Commission On " + src.Code }

// syncCommission keeps the commission entries of a bill or work (src) in step with it, inside src's transaction:
// each partner's open (unsettled) entry holds what src earns them now less what their settled entries already
// counted, and goes when that is nothing. live is false when src is being deleted. It answers the entries it
// changed, for the search index.
func (a *App) syncCommission(ctx context.Context, c *gin.Context, src Record, live bool) ([]Record, error) {
	if !slices.Contains(affiliateKinds, src.Kind) || src.Type == commissionType {
		return nil, nil
	}
	entries, err := a.findRecords(ctx, "works", bson.M{"tid": tenant(c), "aff_src": src.ID, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		return nil, err
	}
	want := map[string]int64{}
	if live && src.Status != "draft" && src.AffiliateID != "" && src.AffiliatePaise != 0 {
		want[src.AffiliateID] = src.AffiliatePaise
	}
	open, changed := map[string]Record{}, []Record{}
	for _, w := range entries {
		switch {
		case w.IsSettle:
			want[w.CustomerID] -= w.AmountPaise
		case open[w.CustomerID].ID == "":
			open[w.CustomerID] = w
		default: // a second open entry for one partner (a restore may bring one): it goes
			gone, e := a.dropCommission(ctx, c, w)
			if e != nil {
				return nil, e
			}
			changed = append(changed, gone)
		}
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	partners := slices.Sorted(maps.Keys(want))
	for id := range open {
		if _, listed := want[id]; !listed {
			partners = append(partners, id)
		}
	}
	for _, partner := range partners {
		amount, w := want[partner], open[partner]
		switch {
		case w.ID != "" && amount == 0:
			gone, e := a.dropCommission(ctx, c, w)
			if e != nil {
				return nil, e
			}
			changed = append(changed, gone)
		case w.ID != "":
			if w.AmountPaise == amount && w.Date == src.Date && w.Name == commissionName(src) && w.AffiliateBps == src.AffiliateBps {
				continue
			}
			before := w
			if _, e := a.postWork(ctx, c, w, -1); e != nil {
				return nil, e
			}
			w.AmountPaise, w.AffiliateBps, w.Date, w.Name, w.UpdatedAt = amount, src.AffiliateBps, src.Date, commissionName(src), now
			var e error
			if w.Balance, e = a.postWork(ctx, c, w, 1); e != nil {
				return nil, e
			}
			if e = a.saveRecord(ctx, w); e != nil {
				return nil, e
			}
			if e = a.auditChange(ctx, c, "updated works", "works", w.ID, w.Code+" · follows "+src.Code, before, w); e != nil {
				return nil, e
			}
			changed = append(changed, w)
		case amount != 0:
			id := uuid.NewString()
			w = Record{ID: id, TenantID: tenant(c), Kind: "works", Code: kinds["works"] + "-" + strings.ToUpper(id[:8]), Type: commissionType, Name: commissionName(src), Metal: src.Metal,
				CustomerID: partner, Date: src.Date, Status: "recorded", AmountPaise: amount, AffiliateBps: src.AffiliateBps, AffSource: src.ID, CreatedAt: now, UpdatedAt: now}
			var e error
			if w.Balance, e = a.postWork(ctx, c, w, 1); e != nil {
				return nil, e
			}
			if e = a.saveRecord(ctx, w); e != nil {
				return nil, e
			}
			if e = a.auditChange(ctx, c, "created works", "works", w.ID, w.Code+" · commission on "+src.Code, nil, w); e != nil {
				return nil, e
			}
			changed = append(changed, w)
		}
	}
	return changed, nil
}

// dropCommission reverses a commission entry and deletes it, as deleting a work does.
func (a *App) dropCommission(ctx context.Context, c *gin.Context, w Record) (Record, error) {
	if _, err := a.postWork(ctx, c, w, -1); err != nil {
		return w, err
	}
	before := w
	now := time.Now().UTC()
	w.IsDelete, w.DeletedAt, w.DeletedBy, w.UpdatedAt = true, &now, actor(c).ID, now
	if _, err := a.col("works").UpdateOne(ctx, bson.M{"_id": w.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now, "d_by": actor(c).ID, "u_at": now}}); err != nil {
		return w, err
	}
	return w, a.auditChange(ctx, c, "deleted works", "works", w.ID, w.Code+" · its source changed", before, w)
}

// commissionFixed refuses a hand edit or delete of a commission entry: it follows the bill or work it is for.
func commissionFixed(r Record) error {
	if r.Type == commissionType {
		return businessError(r.Code + " is an affiliate commission; it follows its bill or work, so change that instead")
	}
	return nil
}
