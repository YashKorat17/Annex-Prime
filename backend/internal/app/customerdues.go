package app

import (
	"annexprime/backend/internal/algorithms"
	"context"
	"fmt"
	"log"
	"strings"
	"time"

	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Customer dues (Settings → Notifications → Customer dues): a customer's balance in a metal is its bills less its
// payments (the books keep it as the closing amount and fine). When it is at least the amounts set, and the customer's
// last payment to the company in that metal (with none yet, its first bill there) is more than the days set, the company
// gets a notification (and with DueMail an email) naming the customer, what is owed and since when, and again every that
// many days while it lasts (dueNotice keeps when each went). A new bill does not restart the count: only a payment does. The rules are algorithms.DueAlert; the bills still open come from
// algorithms.Settle, the rules every bill's paid state follows.

// dueNotice is when a customer's dues in one metal were last notified. ID: tid|customer|metal.
type dueNotice struct {
	ID       string    `bson:"_id"`
	TenantID string    `bson:"tid"`
	At       time.Time `bson:"at"`
}

// settleBill is an invoice as algorithms.Settle takes it: its total, its fine and what payments linked to it paid.
func settleBill(r Record) algorithms.SettleBill {
	var fine int64
	for _, l := range r.Lines {
		fine += l.FineMg
	}
	return algorithms.SettleBill{ID: r.ID, Date: r.Date, AmountPaise: r.AmountPaise, FineMg: fine, LinkedPaise: r.PaidPaise, Paid: r.Status == "paid"}
}

// billStatus is a settled bill's state in the app's words: paid, partial, or issued (posted and unpaid).
func billStatus(s string) string {
	if s == algorithms.BillUnpaid {
		return "issued"
	}
	return s
}

// autoCustomerDues looks for customer dues every hour; each company is looked at once a day, from 9 in the morning.
func (a *App) autoCustomerDues() {
	time.Sleep(8 * time.Minute)
	for {
		safely("customer dues", a.noticeCustomerDues)
		time.Sleep(time.Hour)
	}
}

func (a *App) noticeCustomerDues() {
	if time.Now().In(ist).Hour() < 9 {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	defer cancel()
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"set.due_on": true, "del_at": bson.M{"$exists": false}})
	if err != nil {
		log.Printf("customer dues: %v", err)
		return
	}
	var companies []Company
	if err := cur.All(ctx, &companies); err != nil {
		log.Printf("customer dues: %v", err)
		return
	}
	for _, company := range companies {
		if company.DeleteAt != nil {
			continue
		}
		if err := a.customerDues(ctx, company); err != nil {
			log.Printf("customer dues of %s: %v", company.ID, err)
		}
	}
}

// dateSpan is the oldest and newest date of a customer's bills or payments in one metal.
type dateSpan struct{ First, Last string }

// datesOf is the oldest and newest date of a company's posted bills or payments, by customer and stored metal.
func (a *App) datesOf(ctx context.Context, kind string, match bson.M) (map[string]dateSpan, error) {
	cur, err := a.col(kind).Aggregate(ctx, bson.A{bson.M{"$match": match}, bson.M{"$group": bson.M{"_id": bson.M{"p": "$cus_id", "c": "$c"}, "f": bson.M{"$min": "$date"}, "d": bson.M{"$max": "$date"}}}})
	if err != nil {
		return nil, err
	}
	var rows []struct {
		ID struct {
			P string `bson:"p"`
			C string `bson:"c"`
		} `bson:"_id"`
		F string `bson:"f"`
		D string `bson:"d"`
	}
	if err := cur.All(ctx, &rows); err != nil {
		return nil, err
	}
	out := make(map[string]dateSpan, len(rows))
	for _, r := range rows {
		out[r.ID.P+"|"+r.ID.C] = dateSpan{First: r.F, Last: r.D}
	}
	return out, nil
}

// customerDues notifies one company of its customers' dues (see the top of this file).
func (a *App) customerDues(ctx context.Context, company Company) error {
	set := settingsOf(company)
	if !set.DueAlert || set.DueDays < 1 {
		return nil
	}
	tid, now := company.ID, time.Now().UTC()
	today := now.In(ist).Format(time.DateOnly)
	live := bson.M{"$ne": true}
	bills, err := a.datesOf(ctx, "invoices", bson.M{"tid": tid, "status": bson.M{"$in": bson.A{"issued", "partial", "paid"}}, "is_delete": live})
	if err != nil {
		return err
	}
	// Payments the customer made (not ones the company paid out).
	pays, err := a.datesOf(ctx, "payments", bson.M{"tid": tid, "status": "completed", "dir": bson.M{"$ne": "paid"}, "is_delete": live})
	if err != nil {
		return err
	}
	customers, err := a.findRecords(ctx, "customers", bson.M{"tid": tid, "is_delete": live, "is_settle": live}, options.Find().SetLimit(20000))
	if err != nil {
		return err
	}
	var lines []string
	link := "/customers"
	for _, p := range customers {
		for _, m := range metalsOf(set) {
			metal := Metal(m.Name)
			owed, fine := p.closingAmount(metal), p.closingFine(metal)
			if m.Type == "imitation" {
				fine = 0
			}
			key := p.ID + "|" + metalBSON(metal)
			bill, lastPay := bills[key], pays[key].Last
			on, days := algorithms.DueAlert(owed, fine, set.DueMinPaise, set.DueMinFineMg, lastPay, bill.First, today, set.DueDays)
			if !on {
				continue
			}
			// Claimed first, so two runs at once send nothing twice; again only once DueDays have gone by.
			id := tid + "|" + p.ID + "|" + string(metal)
			again := now.AddDate(0, 0, -set.DueDays)
			res, e := a.db.Collection("due_notices").UpdateOne(ctx, bson.M{"_id": id, "$or": bson.A{bson.M{"at": bson.M{"$lte": again}}, bson.M{"at": bson.M{"$exists": false}}}},
				bson.M{"$set": bson.M{"tid": tid, "at": now}}, options.UpdateOne().SetUpsert(true))
			if e != nil {
				if mongo.IsDuplicateKeyError(e) {
					continue // notified less than DueDays ago
				}
				return e
			}
			if res.ModifiedCount == 0 && res.UpsertedCount == 0 {
				continue
			}
			owes := []string{}
			if owed > 0 {
				owes = append(owes, rupees(owed))
			}
			if fine > 0 {
				owes = append(owes, gramsText(fine)+" g fine "+strings.ToLower(string(metal)))
			}
			when := []string{}
			if lastPay != "" {
				when = append(when, "last payment "+lastPay)
			} else {
				when = append(when, "no payment yet", "first bill "+bill.First)
			}
			if bill.Last != "" && bill.Last != bill.First {
				when = append(when, "last bill "+bill.Last)
			}
			lines = append(lines, fmt.Sprintf("%s owes %s in %s, no payment for %d days (%s)", p.Name, strings.Join(owes, " and "), metal, days, strings.Join(when, ", ")))
			link = "/customers/" + p.ID
		}
	}
	if len(lines) == 0 {
		return nil
	}
	text := lines[0]
	if len(lines) > 1 {
		link = "/customers"
		more := lines[:min(3, len(lines))]
		text = fmt.Sprintf("%d customers have not paid for over %d days: %s", len(lines), set.DueDays, strings.Join(more, "; "))
		if len(lines) > 3 {
			text += "…"
		}
	}
	a.notice(ctx, tid, Notice{Kind: noticeDue, Text: text, Link: link}, false)
	if set.DueMail {
		body := strings.Join(lines, ".\r\n") + ".\r\n\r\nSee them in AnnexOne under Customers. Change this in Settings, Notifications, Customer dues.\r\n"
		a.spawn("dues email", func() { a.mailCompany(tid, "Customer dues on AnnexOne", body) })
	}
	return nil
}
