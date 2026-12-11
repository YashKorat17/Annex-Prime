package app

import (
	"annexprime/backend/internal/algorithms"
	"cmp"
	"context"
	"errors"
	"fmt"
	"log"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// AES, the Annex Ecosystem: an invoice billed to a customer who is also on AnnexOne reaches that
// company. The customer names it by username or GSTIN. The invoice stays one document in the seller's
// records, stamped with the company it reached, so a later payment, edit or delete shows there at once;
// listAES shows that company only what a printed bill shows.
//
// A company's GSTIN is typed at registration and not verified, so holding one proves nothing: anyone
// could register with another business's GSTIN to collect what is billed to it. A seller's customer
// therefore reaches a company by GSTIN only once the seller has confirmed that company (AESOk, on the
// AES page or with Find). A username is the seller's own choice of company, so it needs no check.

// aesCompany finds the company behind a username, GSTIN, or mobile number; named says the username (or mobile owner) found it.
func (a *App) aesCompany(ctx context.Context, username, gstin string) (Company, bool, error) {
	var company Company
	err := docdb.ErrNoDocuments
	if username != "" {
		if err = a.db.Collection("companies").FindOne(ctx, bson.M{"uname": username}).Decode(&company); err == nil {
			return company, true, nil
		}
		if !errors.Is(err, docdb.ErrNoDocuments) {
			return company, false, err
		}
		var u User
		if err = a.db.Collection("users").FindOne(ctx, bson.M{"uname": username, "active": true}).Decode(&u); err == nil {
			return company, true, a.readCompany(ctx, u.TenantID, &company)
		}
		if !errors.Is(err, docdb.ErrNoDocuments) {
			return company, false, err
		}
	}
	if gstin != "" {
		err = a.db.Collection("companies").FindOne(ctx, bson.M{"gstin": gstin}).Decode(&company)
		if err == nil {
			return company, false, nil
		}
	}
	// Try matching by phone/mobile number
	digits := digitsOf(username)
	if len(digits) >= 7 {
		last10 := digits
		if len(last10) > 10 {
			last10 = last10[len(last10)-10:]
		}
		phoneRegex := strings.Join(strings.Split(last10, ""), `[^0-9]*`) + "$"
		if err = a.db.Collection("companies").FindOne(ctx, bson.M{"phone": bson.M{"$regex": phoneRegex}}).Decode(&company); err == nil {
			return company, true, nil
		}
	}
	return company, false, err
}

// aesTarget is the company an invoice to this party would reach; a blank company means none, because
// the party is not on AnnexOne, is the seller itself, or one of the two has turned this off. sure says
// it may go now; otherwise a GSTIN found it and the seller has not confirmed that company.
func (a *App) aesTarget(ctx context.Context, tid string, party Record) (Company, bool, error) {
	if party.Username == "" && party.GSTIN == "" {
		return Company{}, false, nil
	}
	var from Company
	if err := a.readCompany(ctx, tid, &from); err != nil {
		return Company{}, false, err
	}
	if settingsOf(from).AESSendOff {
		return Company{}, false, nil
	}
	to, named, err := a.aesCompany(ctx, party.Username, party.GSTIN)
	if errors.Is(err, docdb.ErrNoDocuments) {
		return Company{}, false, nil
	}
	if err != nil || to.ID == tid || settingsOf(to).AESReceiveOff {
		return Company{}, false, err
	}
	return to, named || party.AESOk == to.ID, nil
}

// aesKinds are what reaches the company a customer is: invoices, payments made with it, and purchase orders
// to it as a supplier (only orders of type purchase are ever stamped; see shareOrder and aesOnly).
var aesKinds = []string{"invoices", "payments", "orders"}

// aesOnly narrows a filter to what of a kind may reach another company: of orders, purchase orders alone, and
// never an invoice converted from one received on AES (AESFrom).
func aesOnly(kind string, filter bson.M) bson.M {
	if kind == "orders" {
		filter["type"] = "purchase"
	}
	filter["aes_from"] = bson.M{"$exists": false}
	return filter
}

// aesSource checks the invoice a new one says it was converted from: one another company sent this one on AES,
// still there. Anything else is cleared, so the mark cannot keep an ordinary invoice off AES.
func (a *App) aesSource(ctx context.Context, tid string, r *Record) error {
	if r.Kind != "invoices" || r.AESFrom == "" {
		r.AESFrom = ""
		return nil
	}
	n, err := a.col("invoices").CountDocuments(ctx, bson.M{"_id": r.AESFrom, "aes_to": tid, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		return err
	}
	if n == 0 {
		r.AESFrom = ""
	}
	return nil
}

// aesConverted marks the invoice a bill was converted from (aesSource) as in this company's books under the bill's
// code, so the seller's Sent tab shows it; on false (the bill deleted) it takes the mark off, if it still names this
// bill. It says whose invoice it was, for their pages to hear of it.
func (a *App) aesConverted(ctx context.Context, tid string, r Record, on bool) (string, error) {
	if r.Kind != "invoices" || r.AESFrom == "" {
		return "", nil
	}
	filter := bson.M{"_id": r.AESFrom, "aes_to": tid, "is_delete": bson.M{"$ne": true}}
	change := bson.M{"$set": bson.M{"aes_cv": r.Code, "aes_add": time.Now().UTC().Truncate(time.Millisecond)}, "$unset": bson.M{"aes_rem": ""}}
	if !on {
		filter["aes_cv"] = r.Code
		change = bson.M{"$unset": bson.M{"aes_cv": "", "aes_add": ""}}
	}
	var from Record
	err := a.col("invoices").FindOneAndUpdate(ctx, filter, change, options.FindOneAndUpdate().SetProjection(bson.M{"tid": 1})).Decode(&from)
	if errors.Is(err, docdb.ErrNoDocuments) {
		return "", nil
	}
	return from.TenantID, err
}

// orderType is an order's type: purchase (to a supplier), or blank for a customer's order.
func orderType(t string) string {
	if t == "purchase" {
		return "purchase"
	}
	return ""
}

// shareOrder sends a purchase order to its supplier when the supplier is on AnnexOne (as shareInvoice does
// an invoice); a customer's order goes nowhere, so its stamp is cleared.
func (a *App) shareOrder(ctx context.Context, tid string, r *Record) error {
	if r.Type != "purchase" {
		r.AESTo, r.AESName, r.AESAt, r.AESAdded, r.AESRemind = "", "", time.Time{}, nil, nil
		return nil
	}
	return a.shareInvoice(ctx, tid, r)
}

// shareInvoice stamps an invoice or payment being saved with the company it reaches, or clears the stamp. It
// runs on every save, so a changed customer or a setting turned off takes effect with the save.
func (a *App) shareInvoice(ctx context.Context, tid string, r *Record) error {
	r.AESAdded, r.AESRemind = nil, nil // changed: the company it reached checks its books again
	var to Company
	if r.Status != "draft" && r.AESFrom == "" {
		party, e := a.getRecord(ctx, tid, "customers", r.CustomerID)
		if e != nil {
			return businessError("Select a customer from this company")
		}
		found, sure, e := a.aesTarget(ctx, tid, party)
		if e != nil {
			return e
		}
		if sure {
			to = found
		}
	}
	if to.ID != r.AESTo {
		r.AESAt, r.AESConv = time.Time{}, ""
		if to.ID != "" {
			r.AESAt = time.Now().UTC().Truncate(time.Millisecond)
		}
	}
	r.AESTo, r.AESName = to.ID, to.Name
	return nil
}

// emitShared sends aes.shared for a saved invoice, payment or purchase order (events.go), so the company it
// reached, and any it left, hear of it (shareNotice) once the request has answered.
func (a *App) emitShared(was string, r Record) {
	if (r.Kind != "invoices" && r.Kind != "payments" && r.Kind != "orders") || (was == "" && r.AESTo == "") {
		return
	}
	a.emit(Event{Type: "aes.shared", TID: r.TenantID, ID: r.ID, Kind: r.Kind, Code: r.Code, To: r.AESTo, Was: was, Deleted: r.IsDelete})
}

// emitDelivered sends aes.delivered: n invoices reached a company at once (deliver).
func (a *App) emitDelivered(to string, n int64) {
	if n > 0 && to != "" {
		a.emit(Event{Type: "aes.delivered", TID: to, To: to, Count: int(n)})
	}
}

// shareNotice tells the company a saved invoice reached, and any company it left, what happened to it.
func (a *App) shareNotice(was string, r Record) {
	if (r.Kind != "invoices" && r.Kind != "payments" && r.Kind != "orders") || (was == "" && r.AESTo == "") {
		return
	}
	what := map[string]string{"invoices": "invoice", "payments": "payment", "orders": "purchase order"}[r.Kind]
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	var from Company
	if err := a.readCompany(ctx, r.TenantID, &from); err != nil {
		log.Printf("AES: reading seller %s failed: %v", r.TenantID, err)
		return
	}
	if was != "" && (was != r.AESTo || r.IsDelete) {
		a.notice(ctx, was, Notice{Kind: noticeAES, Text: from.Name+" withdrew "+what+" "+r.Code, Link: "/aes", From: from.Name, Ref: r.Code}, false)
	}
	switch {
	case r.AESTo == "" || r.IsDelete:
	case was == r.AESTo:
		a.notice(ctx, r.AESTo, Notice{Kind: noticeAES, Text: from.Name+" changed "+what+" "+r.Code+"; check it in your books", Link: "/aes/"+r.ID, From: from.Name, Ref: r.Code}, false)
	default:
		a.notice(ctx, r.AESTo, Notice{Kind: noticeAES, Text: from.Name+" sent you "+what+" "+r.Code, Link: "/aes/"+r.ID, From: from.Name, Ref: r.Code}, true)
	}
}

// notice adds to a company's notifications; email also sends it to the company's addresses.
func noticeTitle(n Notice) string {
	switch n.Kind {
	case noticeReminder:
		return "Annex Reminder · AnnexOne"
	case noticeDue:
		return "Customer dues · AnnexOne"
	case noticeWorkDue:
		return "Works due · AnnexOne"
	case noticeOrder:
		return "New order · AnnexOne"
	case noticePayment:
		return "Payment · AnnexOne"
	case noticeAES:
		return "Annex Ecosystem · AnnexOne"
	case noticeMatch:
		return "GSTIN match · AnnexOne"
	case noticeProcess:
		return "Process update · AnnexOne"
	case noticeComment:
		return "Product comment · AnnexOne"
	case noticeCare:
		return "Customer care · AnnexOne"
	case noticeProblem:
		return "Problem report · AnnexOne"
	case noticeMessage:
		return "New message · AnnexOne"
	default:
		return "Notification · AnnexOne"
	}
}

// A missed notice costs less than a refused save, so a failure is only logged.
func (a *App) notice(ctx context.Context, tid string, n Notice, email bool) {
	n.ID, n.TenantID, n.Read, n.Archived, n.At = uuid.NewString(), tid, false, false, time.Now().UTC().Truncate(time.Millisecond)
	text := n.Text
	if _, err := a.db.Collection("notices").InsertOne(ctx, n); err != nil {
		log.Printf("notice for %s failed: %v", tid, err)
	}
	// ponytail: a notice may be written inside a transaction, so its pages hear of it a second later, once
	// it has committed; pass the announcement out of the transaction if a slow commit ever beats that.
	time.AfterFunc(time.Second, func() {
		a.changed(tid, "notices", "")
		bg, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		_, _ = a.toPrinter(bg, tid, "", "notice", gin.H{
			"id":    n.ID,
			"kind":  n.Kind,
			"title": noticeTitle(n),
			"body":  n.Text,
			"link":  n.Link,
			"from":  n.From,
			"ref":   n.Ref,
			"at":    n.At,
		})
	})
	if email {
		a.spawn("notice email", func() {
			a.mailCompany(tid, "Annex Ecosystem update on AnnexOne", text+".\r\n\r\nSee it in AnnexOne under AES invoices. Turn this off in Settings, Annex Ecosystem.\r\n")
		})
	}
}

// mailCompany emails Settings.MailTo, or the business email. subject must be free of line breaks.
func (a *App) mailCompany(tid, subject, body string) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return
	}
	to := settingsOf(company).MailTo
	if len(to) == 0 {
		to = []string{company.Email}
	}
	for _, addr := range to {
		if err := a.mail(addr, subject, body); err != nil {
			log.Printf("email to %s failed: %v", addr, err)
		}
	}
}

// deliver stamps a seller's saved invoices to these customers, and says how many newly reached the company.
func (a *App) deliver(ctx context.Context, tid string, customers []string, to Company) (int64, error) {
	now := time.Now().UTC().Truncate(time.Millisecond)
	var sent int64
	for _, kind := range aesKinds {
		res, err := a.col(kind).UpdateMany(ctx, aesOnly(kind, bson.M{"tid": tid, "cus_id": bson.M{"$in": customers}, "status": bson.M{"$ne": "draft"}, "is_delete": bson.M{"$ne": true}, "aes_to": bson.M{"$ne": to.ID}}), bson.M{"$set": bson.M{"aes_to": to.ID, "aes_at": now, "u_at": now}, "$unset": bson.M{"aes_add": "", "aes_rem": "", "aes_cv": ""}})
		if err != nil {
			return sent, err
		}
		sent += res.ModifiedCount
	}
	return sent, nil
}

// shareCustomer delivers a customer's saved invoices after what says who they are changed, or takes
// them back, and says how many went and came back.
func (a *App) shareCustomer(ctx context.Context, tid string, party Record) (to Company, sent, taken int64, err error) {
	found, sure, err := a.aesTarget(ctx, tid, party)
	if err != nil {
		return Company{}, 0, 0, err
	}
	if sure {
		sent, err = a.deliver(ctx, tid, []string{party.ID}, found)
		return found, sent, 0, err
	}
	for _, kind := range aesKinds {
		res, err := a.col(kind).UpdateMany(ctx, bson.M{"tid": tid, "cus_id": party.ID, "aes_to": bson.M{"$gt": ""}}, bson.M{"$set": bson.M{"u_at": time.Now().UTC()}, "$unset": bson.M{"aes_to": "", "aes_at": "", "aes_add": "", "aes_rem": "", "aes_cv": ""}})
		if err != nil {
			return Company{}, 0, taken, err
		}
		taken += res.ModifiedCount
	}
	return Company{}, 0, taken, nil
}

// askCustomer tells a seller that a customer it just saved has a GSTIN a company on AnnexOne holds,
// so nothing goes to that company until the seller confirms it.
func (a *App) askCustomer(party Record) {
	if party.Kind != "customers" || party.GSTIN == "" {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	to, sure, err := a.aesTarget(ctx, party.TenantID, party)
	if err != nil {
		log.Printf("AES: checking customer %s failed: %v", party.ID, err)
		return
	}
	if to.ID != "" && !sure && party.AESNo != to.ID {
		a.askNotice(ctx, party, to, false)
	}
}

// askNotice asks a seller to confirm the company holding a customer's GSTIN.
func (a *App) askNotice(ctx context.Context, party Record, to Company, email bool) {
	a.notice(ctx, party.TenantID, Notice{Kind: noticeMatch, Text: to.Name+" on AnnexOne holds the GSTIN of your customer "+party.Name+". Check it is them before invoices go there", Link: "/aes?tab=matches", From: to.Name}, email)
}

// claimInvoices gives a company what Annex users have already billed to it: invoices of customers that
// hold a username in it or, once the seller has confirmed it, its GSTIN. Customers still to be confirmed
// come back in waiting. It runs when a company joins, and when its GSTIN, a username or its choice to
// receive changes.
func (a *App) claimInvoices(ctx context.Context, company Company) (int64, []Record, error) {
	if settingsOf(company).AESReceiveOff {
		return 0, nil, nil
	}
	cur, err := a.db.Collection("users").Find(ctx, bson.M{"tid": company.ID, "active": true, "uname": bson.M{"$gt": ""}})
	if err != nil {
		return 0, nil, err
	}
	var members []User
	if err = cur.All(ctx, &members); err != nil {
		return 0, nil, err
	}
	match := bson.A{}
	if company.GSTIN != "" {
		match = append(match, bson.M{"gstin": company.GSTIN})
	}
	if company.Username != "" {
		match = append(match, bson.M{"uname": company.Username})
	}
	for _, u := range members {
		match = append(match, bson.M{"uname": u.Username})
	}
	if company.Phone != "" {
		digits := digitsOf(company.Phone)
		if len(digits) >= 7 {
			last10 := digits
			if len(last10) > 10 {
				last10 = last10[len(last10)-10:]
			}
			match = append(match, a.phoneMatch(ctx, last10))
		}
	}
	if len(match) == 0 {
		return 0, nil, nil
	}
	parties, err := a.findRecords(ctx, "customers", bson.M{"tid": bson.M{"$ne": company.ID}, "is_delete": bson.M{"$ne": true}, "$or": match})
	if err != nil {
		return 0, nil, err
	}
	bySeller, waiting := map[string][]string{}, []Record{}
	for _, p := range parties {
		// The same search as a save, so a customer with this GSTIN but another company's username stays theirs.
		to, sure, e := a.aesTarget(ctx, p.TenantID, p)
		if e != nil {
			return 0, nil, e
		}
		switch {
		case to.ID != company.ID:
		case sure:
			bySeller[p.TenantID] = append(bySeller[p.TenantID], p.ID)
		case p.AESNo != company.ID:
			waiting = append(waiting, p)
		}
	}
	var claimed int64
	for seller, ids := range bySeller {
		n, e := a.deliver(ctx, seller, ids, company)
		if e != nil {
			return claimed, waiting, e
		}
		claimed += n
	}
	return claimed, waiting, nil
}

// claimed runs claimInvoices, tells the company in one notice, and asks each seller who has to confirm
// it. A company holding a customer's GSTIN is news to the seller, so that goes by email too. What
// started it is already saved, so a failure is only logged.
func (a *App) claimed(ctx context.Context, company Company) {
	n, waiting, err := a.claimInvoices(ctx, company)
	if err != nil {
		log.Printf("AES: finding invoices for %s failed: %v", company.ID, err)
		return
	}
	a.sentNotice(ctx, company.ID, n)
	for _, p := range waiting {
		a.askNotice(ctx, p, company, true)
	}
}

// linkAnnexUserByPhone checks existing records (customers, products) whose phone numbers match this joining business's phone,
// and sets their username so they are connected on AnnexOne.
func (a *App) linkAnnexUserByPhone(ctx context.Context, company Company, username string) {
	if company.Phone == "" || username == "" {
		return
	}
	digits := digitsOf(company.Phone)
	if len(digits) < 7 {
		return
	}
	last10 := digits
	if len(last10) > 10 {
		last10 = last10[len(last10)-10:]
	}
	filter := merge(a.phoneMatch(ctx, last10), bson.M{
		"$or": bson.A{
			bson.M{"uname": ""},
			bson.M{"uname": bson.M{"$exists": false}},
		},
	})
	for _, col := range []string{"customers", "products"} {
		res, err := a.db.Collection(col).UpdateMany(ctx, filter, bson.M{"$set": bson.M{"uname": username, "u_at": time.Now().UTC()}})
		if err != nil {
			log.Printf("AES: linking %s by phone failed: %v", col, err)
		} else if res.ModifiedCount > 0 {
			log.Printf("AES: linked %d %s record(s) with phone %s to username %s", res.ModifiedCount, col, company.Phone, username)
		}
	}
}

// sentNotice tells a company that invoices reached it together.
func (a *App) sentNotice(ctx context.Context, tid string, n int64) {
	if n > 0 {
		a.notice(ctx, tid, Notice{Kind: noticeAES, Text: fmt.Sprintf("Annex users have sent you %d invoice%s", n, map[bool]string{true: "", false: "s"}[n == 1]), Link: "/aes"}, true)
	}
}

// aesInvoice is an invoice another company billed to this one, with what printing it needs.
type aesInvoice struct {
	Record
	From  Company `json:"from"`  // the seller, as its bills show it
	Party Record  `json:"party"` // this company, as the seller's customer
}

// sharedCopy keeps what a printed bill shows. Which product and rack a line came from, the stock it moved
// at, the low stock rows it was ordered for and the seller's comments stay with the seller.
func sharedCopy(r Record) Record {
	lines := slices.Clone(r.Lines)
	for i := range lines {
		lines[i].ProductID, lines[i].RackID, lines[i].RackName, lines[i].StockTouchBps, lines[i].LowFor = "", "", "", 0, nil
	}
	return Record{ID: r.ID, Kind: r.Kind, Code: r.Code, Metal: r.Metal, Type: r.Type, Status: r.Status, Date: r.Date, DueDate: r.DueDate, Notes: r.Notes, NoTax: r.NoTax, IGST: r.IGST,
		DiscountPaise: r.DiscountPaise, AmountPaise: r.AmountPaise, PaidPaise: r.PaidPaise, CustomerID: r.CustomerID, CustomerName: r.CustomerName, Lines: lines, Balance: r.Balance, AESAt: r.AESAt, AESAccept: r.AESAccept, CreatedAt: r.CreatedAt, UpdatedAt: r.UpdatedAt}
}

// sharedPayment keeps what a payment receipt shows.
func sharedPayment(r Record) Record {
	return Record{ID: r.ID, Kind: r.Kind, Code: r.Code, Metal: r.Metal, Status: r.Status, Direction: r.Direction, Date: r.Date, Method: r.Method, Notes: r.Notes, Parts: r.Parts, AmountPaise: r.AmountPaise, FineMg: r.FineMg, CutFineMg: r.CutFineMg, CutPaise: r.CutPaise, RatePaise: r.RatePaise,
		InvoiceID: r.InvoiceID, CustomerID: r.CustomerID, CustomerName: r.CustomerName, Balance: r.Balance, CreatedAt: r.CreatedAt, UpdatedAt: r.UpdatedAt}
}

// sharedCompany is the seller as its bills show it, with its logo (any signed-in business may read a logo, see
// getImage). Its signature image is readable only inside its company, so a received copy prints the line to sign on instead.
func sharedCompany(c Company) Company {
	out := Company{ID: c.ID, Name: c.Name, BusinessType: c.BusinessType, Email: c.Email, Phone: c.Phone, Address: c.Address, City: c.City, State: c.State, Pincode: c.Pincode, GSTIN: c.GSTIN, PAN: c.PAN, Bank: c.Bank, UPI: c.UPI, Logo: c.Logo, LogoFit: c.LogoFit}
	if c.Print != nil {
		p := *c.Print
		p.SignImage = ""
		out.Print = &p
	}
	return out
}

// listAES lists the invoices, payments and purchase orders Annex users have sent this company, newest first (limit:
// 15 unless asked, up to 500), and the processes they make for it (processes, see aesProcesses).
// ponytail: the newest 500 in one reply; page it if a company receives more.
func (a *App) listAES(c *gin.Context) {
	limit, good := listLimit(c, 500)
	if !good {
		return
	}
	ctx := c.Request.Context()
	bills := []Record{}
	for _, kind := range aesKinds {
		rows, err := a.findRecords(ctx, kind, bson.M{"aes_to": tenant(c), "is_delete": bson.M{"$ne": true}}, options.Find().SetSort(bson.D{{Key: "aes_at", Value: -1}, {Key: "_id", Value: 1}}).SetLimit(limit))
		if err != nil {
			dbError(c, err)
			return
		}
		bills = append(bills, rows...)
	}
	slices.SortFunc(bills, func(x, y Record) int { return cmp.Or(y.AESAt.Compare(x.AESAt), cmp.Compare(x.ID, y.ID)) })
	bills = bills[:min(int64(len(bills)), limit)]
	a.withNames(ctx, bills)
	// Sellers and their customers in one query each, not one per bill.
	sellerIDs, partyIDs := make([]string, 0, len(bills)), make([]string, 0, len(bills))
	for _, b := range bills {
		sellerIDs, partyIDs = append(sellerIDs, b.TenantID), append(partyIDs, b.CustomerID)
	}
	var sellerRows []Company
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": sellerIDs}})
	if err == nil {
		err = cur.All(ctx, &sellerRows)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	partyRows, err := a.findRecords(ctx, "customers", bson.M{"_id": bson.M{"$in": partyIDs}, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}})
	if err != nil {
		dbError(c, err)
		return
	}
	sellers, parties, books := map[string]Company{}, map[string]Record{}, map[string]Record{}
	for _, s := range sellerRows {
		sellers[s.ID] = sharedCompany(s)
	}
	for _, p := range partyRows {
		parties[p.ID] = Record{ID: p.ID, Kind: p.Kind, Name: p.Name, BusinessName: p.BusinessName, Email: p.Email, Phones: p.Phones, Address: p.Address, City: p.City, State: p.State, GSTIN: p.GSTIN}
		books[p.ID] = p
	}
	settled, err := a.aesPaid(ctx, bills, books)
	if err != nil {
		dbError(c, err)
		return
	}
	rows := make([]aesInvoice, 0, len(bills))
	for _, b := range bills {
		shared := sharedCopy(b)
		if s, ok := settled[b.ID]; ok {
			shared.PaidPaise, shared.Status = s.PaidPaise, s.Status
		}
		if b.Kind == "payments" {
			shared = sharedPayment(b)
			shared.CustomerID, shared.CustomerName, shared.Balance, shared.AESAt = b.CustomerID, b.CustomerName, b.Balance, b.AESAt
		}
		shared.AESAdded, shared.AESAccept = b.AESAdded, b.AESAccept
		rows = append(rows, aesInvoice{shared, sellers[b.TenantID], parties[b.CustomerID]})
	}
	processes, err := a.aesProcesses(ctx, tenant(c), limit)
	if err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d invoices", len(rows)), "data": rows, "processes": processes, "limit": limit})
}

// aesPaid is what each received invoice shows as paid, and its status. The seller may take a payment without setting
// it against an invoice (the link is optional), so the invoice itself would still read issued after the buyer paid all
// of it. What the buyer still owes the seller in the invoice's metal (that party's closing amount, and fine) is held by
// the newest of the seller's posted bills to it, and every older bill is paid: a bill shows paid once the party's
// balance no longer reaches it. A bill never shows less paid than the seller set against it. books are the seller's
// customers by ID, with their balances. It only reads.
func (a *App) aesPaid(ctx context.Context, bills []Record, books map[string]Record) (map[string]Record, error) {
	type group struct {
		tid, party string
		metal      Metal
		sign       int64
	}
	groups := map[group]bool{}
	for _, b := range bills {
		sign := invoiceSign[typeOf(b.Type)]
		if _, known := books[b.CustomerID]; b.Kind == "invoices" && known && (sign == 1 || sign == -1) {
			groups[group{b.TenantID, b.CustomerID, b.Metal, sign}] = true
		}
	}
	out := map[string]Record{}
	for g := range groups {
		party := books[g.party]
		owed := party.closingAmount(g.metal)
		if party.ClosingAmounts == nil {
			owed = party.ClosingPaise // saved before amounts were kept per metal
		}
		owed, fine := max(g.sign*owed, 0), max(g.sign*party.closingFine(g.metal), 0)
		rows, err := a.findRecords(ctx, "invoices", bson.M{"tid": g.tid, "cus_id": g.party, "c": metalBSON(g.metal), "status": bson.M{"$in": bson.A{"issued", "partial", "paid"}}, "is_delete": bson.M{"$ne": true}},
			options.Find().SetSort(bson.D{{Key: "date", Value: 1}, {Key: "c_at", Value: 1}, {Key: "_id", Value: 1}}).SetProjection(bson.M{"type": 1, "date": 1, "amt": 1, "paid": 1, "status": 1, "lines.fine": 1}))
		if err != nil {
			return nil, err
		}
		// The bills of this side, oldest first, settled by the shared rules (algorithms.Settle) against what the party still owes.
		var in []algorithms.SettleBill
		for _, r := range rows {
			if invoiceSign[typeOf(r.Type)] == g.sign {
				in = append(in, settleBill(r))
			}
		}
		res := algorithms.Settle(algorithms.SettleInput{Bills: in, Owed: &algorithms.SettleOwed{AmountPaise: owed, FineMg: fine}})
		for _, b := range res.Bills {
			out[b.ID] = Record{PaidPaise: b.PaidPaise, Status: billStatus(b.Status)}
		}
	}
	return out, nil
}

// aesJob is one product process (step) another company on AnnexOne makes for this one, which is its customer on
// AES: the step, how far it is, its rates and what it costs so far (AmountPaise: the rates × what the maker's works
// on it did, see stepBilled) and when it finished. Unit says what the rates are per: g, piece, both (RatePaise a
// gram, PieceRatePaise a piece) or blank, the whole step. Who does it and what that worker is paid stay with the maker.
type aesJob struct {
	ID             string     `json:"id"`
	Code           string     `json:"code"`
	Name           string     `json:"name"`
	Status         string     `json:"status"` // pending, in-process or done
	RatePaise      int64      `json:"ratePaise"`
	PieceRatePaise int64      `json:"pieceRatePaise,omitempty"`
	Unit           string     `json:"unit,omitempty"`
	AmountPaise    int64      `json:"amountPaise"`
	CreatedAt      time.Time  `json:"createdAt,omitzero"`
	CompletedAt    *time.Time `json:"completedAt,omitzero"`
	Product        Record     `json:"product"` // its code, name and metal
	From           Company    `json:"from"`
}

// aesParties are the customers of other companies that are this company on AES, as their invoices would reach it:
// by a team member's username, or by its GSTIN once the seller confirmed it (aesTarget, sure).
func (a *App) aesParties(ctx context.Context, company Company) ([]Record, error) {
	if settingsOf(company).AESReceiveOff {
		return nil, nil
	}
	cur, err := a.db.Collection("users").Find(ctx, bson.M{"$or": bson.A{bson.M{"tid": company.ID}, bson.M{"firms": company.ID}}, "active": true, "uname": bson.M{"$gt": ""}}, options.Find().SetProjection(bson.M{"uname": 1}))
	if err != nil {
		return nil, err
	}
	var members []User
	if err = cur.All(ctx, &members); err != nil {
		return nil, err
	}
	match := bson.A{}
	if company.GSTIN != "" {
		match = append(match, bson.M{"gstin": company.GSTIN})
	}
	if company.Username != "" {
		match = append(match, bson.M{"uname": company.Username})
	}
	for _, u := range members {
		match = append(match, bson.M{"uname": u.Username})
	}
	if len(match) == 0 {
		return nil, nil
	}
	found, err := a.findRecords(ctx, "customers", bson.M{"tid": bson.M{"$ne": company.ID}, "is_delete": bson.M{"$ne": true}, "$or": match})
	if err != nil {
		return nil, err
	}
	parties := []Record{}
	for _, p := range found {
		to, sure, e := a.aesTarget(ctx, p.TenantID, p)
		if e != nil {
			return nil, e
		}
		if sure && to.ID == company.ID {
			parties = append(parties, p)
		}
	}
	return parties, nil
}

// aesProcesses are the product processes other companies make for this one, newest first, up to limit: what each
// is, whether it is pending, in process or done, and its cost. They live on the makers' products (Record.Processes),
// so a step the maker finishes or reprices shows here at once.
func (a *App) aesProcesses(ctx context.Context, tid string, limit int64) ([]aesJob, error) {
	jobs := []aesJob{}
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return jobs, err
	}
	parties, err := a.aesParties(ctx, company)
	if err != nil || len(parties) == 0 {
		return jobs, err
	}
	makers, full := map[string]Company{}, map[string]Company{}
	for _, p := range parties {
		maker, known := makers[p.TenantID]
		if !known {
			var c Company
			if err = a.readCompany(ctx, p.TenantID, &c); err != nil {
				return jobs, err
			}
			maker = sharedCompany(c)
			makers[p.TenantID], full[p.TenantID] = maker, c
		}
		products, err := a.findRecords(ctx, "products", bson.M{"tid": p.TenantID, "prc.cus_id": p.ID, "is_delete": bson.M{"$ne": true}}, options.Find().SetProjection(bson.M{"code": 1, "name": 1, "c": 1, "prc": 1}))
		if err != nil {
			return jobs, err
		}
		ids := []string{}
		for _, product := range products {
			for _, s := range product.Processes {
				if s.CustomerID == p.ID {
					ids = append(ids, s.ID)
				}
			}
		}
		works, err := a.stepWorks(ctx, p.TenantID, ids)
		if err != nil {
			return jobs, err
		}
		for _, product := range products {
			shown := Record{ID: product.ID, Kind: "products", Code: product.Code, Name: product.Name, Metal: product.Metal}
			for _, s := range product.Processes {
				if s.CustomerID == p.ID {
					grams, pieces := rateBasis(full[p.TenantID], s.TemplateID)
					unit := map[[2]bool]string{{true, false}: "g", {false, true}: "piece", {true, true}: "both"}[[2]bool{grams, pieces}]
					job := aesJob{ID: s.ID, Code: s.Code, Name: s.Name, Status: s.Status, RatePaise: s.RatePaise, Unit: unit, AmountPaise: stepBilled(full[p.TenantID], s, works[s.ID]), CreatedAt: s.CreatedAt, CompletedAt: s.CompletedAt, Product: shown, From: maker}
					if pieces {
						job.PieceRatePaise = s.PieceRate
					}
					jobs = append(jobs, job)
				}
			}
		}
	}
	slices.SortFunc(jobs, func(x, y aesJob) int { return cmp.Or(y.CreatedAt.Compare(x.CreatedAt), cmp.Compare(x.Code, y.Code)) })
	return jobs[:min(int64(len(jobs)), limit)], nil
}

// processNotice tells the company a product's steps are made for, when it is on AES, that the maker finished them
// and what they cost. It runs after the save (a moment later, so the save has committed), reads the product
// again and tells only of steps still done; each finish is told once, though a retried save may ask twice.
func (a *App) processNotice(tid, productID string, steps []string) {
	time.Sleep(2 * time.Second)
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	product, err := a.getRecord(ctx, tid, "products", productID)
	if err != nil {
		return
	}
	var maker Company
	if err = a.readCompany(ctx, tid, &maker); err != nil {
		return
	}
	works, err := a.stepWorks(ctx, tid, steps)
	if err != nil {
		return
	}
	for _, s := range product.Processes {
		if !slices.Contains(steps, s.ID) || s.Status != "done" || s.CompletedAt == nil {
			continue
		}
		if fresh, e := a.redis.SetNX(ctx, fmt.Sprintf("annexprime:prc-done:%s:%d", s.ID, s.CompletedAt.UnixMilli()), 1, 24*time.Hour).Result(); e != nil || !fresh {
			continue
		}
		party, e := a.getRecord(ctx, tid, "customers", s.CustomerID)
		if e != nil {
			continue
		}
		to, sure, e := a.aesTarget(ctx, tid, party)
		if e != nil || !sure || to.ID == "" {
			continue
		}
		cost := ""
		if v := stepBilled(maker, s, works[s.ID]); v > 0 {
			cost = " (" + rupees(v) + ")"
		}
		a.notice(ctx, to.ID, Notice{Kind: noticeProcess, Text: maker.Name+" finished "+s.Name+cost+" on "+product.Name+" "+product.Code, Link: "/aes?tab=processes", From: maker.Name, Ref: product.Code}, false)
	}
}

// markAdded records that a received invoice or payment is in this company's own books, or takes that back:
// POST /aes/added/:id {added}. Until it is, remindAES reminds the company.
func (a *App) markAdded(c *gin.Context) {
	if !requireWrite(c, "invoices") {
		return
	}
	var in struct {
		Added bool `json:"added"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid answer", err)
		return
	}
	change := bson.M{"$unset": bson.M{"aes_add": "", "aes_cv": ""}}
	message := "Marked as not in your books yet"
	if in.Added {
		change, message = bson.M{"$set": bson.M{"aes_add": time.Now().UTC().Truncate(time.Millisecond)}}, "Marked as added to your books"
	}
	for _, kind := range aesKinds {
		var from Record
		err := a.col(kind).FindOneAndUpdate(c.Request.Context(), bson.M{"_id": c.Param("id"), "aes_to": tenant(c), "is_delete": bson.M{"$ne": true}}, change, options.FindOneAndUpdate().SetProjection(bson.M{"tid": 1})).Decode(&from)
		if errors.Is(err, docdb.ErrNoDocuments) {
			continue
		}
		if err != nil {
			dbError(c, err)
			return
		}
		a.changed(from.TenantID, "records", "") // the seller's Sent tab
		ok(c, 200, message, nil)
		return
	}
	fail(c, 404, "This was withdrawn by the business that sent it")
}

// aesRemindAfter is how long a received invoice or payment may wait before the company is reminded that it is
// not in its own books. ponytail: one wait for everyone; make it a setting if businesses ask for their own.
const aesRemindAfter = 48 * time.Hour

// autoRemindAES checks hourly for invoices and payments that reached a company and are still not in its books.
func (a *App) autoRemindAES() {
	time.Sleep(3 * time.Minute)
	for {
		safely("AES reminders", a.remindAES)
		time.Sleep(time.Hour)
	}
}

// remindAES tells each company, once per invoice or payment (again after the seller changes it), what other
// businesses recorded with it two days ago or more that it has not marked as added to its own books.
func (a *App) remindAES() {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	cutoff := time.Now().UTC().Add(-aesRemindAfter)
	var due []Record
	for _, kind := range aesKinds {
		rows, err := a.findRecords(ctx, kind, bson.M{"aes_to": bson.M{"$gt": ""}, "aes_add": bson.M{"$exists": false}, "aes_rem": bson.M{"$exists": false},
			"is_delete": bson.M{"$ne": true}, "aes_at": bson.M{"$lte": cutoff}, "u_at": bson.M{"$lte": cutoff}}, options.Find().SetLimit(2000).SetProjection(bson.M{"tid": 1, "code": 1, "aes_to": 1}))
		if err != nil {
			log.Printf("AES reminders: %v", err)
			return
		}
		due = append(due, rows...)
	}
	byCompany := map[string][]Record{}
	for _, r := range due {
		byCompany[r.AESTo] = append(byCompany[r.AESTo], r)
	}
	for to, rows := range byCompany {
		var company Company
		if a.readCompany(ctx, to, &company) != nil || settingsOf(company).AESReceiveOff {
			continue
		}
		ids, names := map[string][]string{}, []string{}
		for _, r := range rows {
			ids[r.Kind] = append(ids[r.Kind], r.ID)
			if len(names) < 5 {
				var from Company
				_ = a.readCompany(ctx, r.TenantID, &from)
				names = append(names, r.Code+" from "+from.Name)
			}
		}
		text := fmt.Sprintf("%d invoices, payments and purchase orders businesses recorded with you are not in your books yet: %s", len(rows), strings.Join(names, ", "))
		if len(rows) > len(names) {
			text += " and more"
		}
		a.notice(ctx, to, Notice{Kind: noticeAES, Text: text+". Add them, then mark them as added on the AES page", Link: "/aes"}, true)
		for kind, list := range ids {
			if _, err := a.col(kind).UpdateMany(ctx, bson.M{"_id": bson.M{"$in": list}}, bson.M{"$set": bson.M{"aes_rem": time.Now().UTC().Truncate(time.Millisecond)}}); err != nil {
				log.Printf("AES reminders: %v", err)
			}
		}
	}
}

// findAES finds a business to add as a customer, by the exact username, GSTIN or mobile number. A company that has
// turned receiving off cannot be found.
func (a *App) findAES(c *gin.Context) {
	q := strings.TrimSpace(c.Query("q"))
	if q == "" || len(q) > 30 {
		fail(c, 400, "Enter a username, GSTIN or mobile number")
		return
	}
	company, named, err := a.aesCompany(c.Request.Context(), strings.ToLower(q), strings.ToUpper(q))
	switch {
	case errors.Is(err, docdb.ErrNoDocuments) || (err == nil && settingsOf(company).AESReceiveOff):
		fail(c, 404, "No business on AnnexOne has this username, GSTIN or mobile number")
	case err != nil:
		dbError(c, err)
	case company.ID == tenant(c):
		fail(c, 422, "This is your own business")
	default:
		// The seller sees these details before saving the customer, which confirms the company.
		found := Record{Name: company.Name, GSTIN: company.GSTIN, Email: company.Email, Phones: []string{company.Phone}, Address: company.Address, City: company.City, State: company.State, AESOk: company.ID}
		if company.Username != "" {
			found.Username = company.Username
		} else {
			var u User
			if a.db.Collection("users").FindOne(c.Request.Context(), bson.M{"tid": company.ID, "role": "owner", "active": true}).Decode(&u) == nil && u.Username != "" {
				found.Username = u.Username
			} else if named {
				found.Username = strings.ToLower(q)
			}
		}
		ok(c, 200, "Found "+company.Name, found)
	}
}

// aesMatch is a customer whose GSTIN a company on AnnexOne holds, and what the seller said about it:
// ask (nothing yet), yes or no.
type aesMatch struct {
	Customer Record  `json:"customer"`
	Company  Company `json:"company"`
	Joined   string  `json:"joined"` // the day that company registered, which helps tell a look-alike
	State    string  `json:"state"`
	Invoices int64   `json:"invoices"`
}

// listMatches lists this company's customers found only by GSTIN, with what the seller needs to tell
// whether that company really is them. A company with receiving off cannot be found, so it is left out.
func (a *App) listMatches(c *gin.Context) {
	if !requireWrite(c, "invoices") {
		return
	}
	limit, good := listLimit(c, 500)
	if !good {
		return
	}
	ctx := c.Request.Context()
	parties, err := a.findRecords(ctx, "customers", bson.M{"tid": tenant(c), "is_delete": bson.M{"$ne": true}, "gstin": bson.M{"$gt": ""}})
	if err != nil {
		dbError(c, err)
		return
	}
	gstins := make([]string, len(parties))
	for i, p := range parties {
		gstins[i] = p.GSTIN
	}
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"gstin": bson.M{"$in": gstins}, "_id": bson.M{"$ne": tenant(c)}})
	if err != nil {
		dbError(c, err)
		return
	}
	var holders []Company
	if err = cur.All(ctx, &holders); err != nil {
		dbError(c, err)
		return
	}
	rows := []aesMatch{}
	for _, p := range parties {
		i := slices.IndexFunc(holders, func(h Company) bool { return h.GSTIN == p.GSTIN })
		if i < 0 || settingsOf(holders[i]).AESReceiveOff {
			continue
		}
		if _, named, e := a.aesCompany(ctx, p.Username, ""); e == nil && named {
			continue // their username says who they are
		}
		to := holders[i]
		state := "ask"
		if p.AESOk == to.ID {
			state = "yes"
		} else if p.AESNo == to.ID {
			state = "no"
		}
		n, e := a.col("invoices").CountDocuments(ctx, bson.M{"tid": tenant(c), "cus_id": p.ID, "status": bson.M{"$ne": "draft"}, "is_delete": bson.M{"$ne": true}})
		if e != nil {
			dbError(c, e)
			return
		}
		rows = append(rows, aesMatch{Record{ID: p.ID, Kind: p.Kind, Code: p.Code, Name: p.Name, GSTIN: p.GSTIN}, Company{ID: to.ID, Name: to.Name, Email: to.Email, Phone: to.Phone, City: to.City, State: to.State, GSTIN: to.GSTIN}, to.CreatedAt.In(time.FixedZone("IST", 19800)).Format("2006-01-02"), state, n})
		if int64(len(rows)) == limit {
			break
		}
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d GSTIN matches", len(rows)), "data": rows})
}

// decideMatch records the seller's answer about a company holding a customer's GSTIN: yes sends the
// customer's saved invoices there, and no takes back any that went. The answer holds for that company
// only; another company taking the GSTIN later is asked about again.
func (a *App) decideMatch(c *gin.Context) {
	if !requireWrite(c, "invoices") {
		return
	}
	var in struct {
		CustomerID string `json:"customerId"`
		CompanyID  string `json:"companyId"`
		Send       bool   `json:"send"`
	}
	if c.ShouldBindJSON(&in) != nil || in.CustomerID == "" || in.CompanyID == "" {
		fail(c, 400, "Choose a customer and a business")
		return
	}
	var to Company
	var sent, taken int64
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		party, e := a.getRecord(ctx, tenant(c), "customers", in.CustomerID)
		if e != nil {
			return businessError("This customer is unavailable")
		}
		before := party
		holder, _, e := a.aesCompany(ctx, "", party.GSTIN)
		if errors.Is(e, docdb.ErrNoDocuments) || (e == nil && holder.ID != in.CompanyID) {
			return businessError("This match has changed; reload and try again")
		}
		if e != nil {
			return e
		}
		party.AESOk, party.AESNo = "", holder.ID
		if in.Send {
			party.AESOk, party.AESNo = holder.ID, ""
		}
		party.UpdatedAt = time.Now().UTC()
		if e = a.saveRecord(ctx, party); e != nil {
			return e
		}
		if to, sent, taken, e = a.shareCustomer(ctx, tenant(c), party); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated customers", "customers", party.ID, party.Code+" · "+map[bool]string{true: "confirmed", false: "turned down"}[in.Send]+" "+holder.Name, before, party)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.emitDelivered(to.ID, sent)
	if taken > 0 {
		tid := tenant(c)
		a.emit(Event{Type: "aes.withdrawn", TID: tid, To: in.CompanyID, Count: int(taken)})
	}
	ok(c, 200, map[bool]string{true: "Their invoices go to them now", false: "Nothing goes to this business"}[in.Send], nil)
}

// takenNotice tells a company that a seller took its invoices back.
func (a *App) takenNotice(from, to string, n int64) {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	var seller Company
	if err := a.readCompany(ctx, from, &seller); err != nil {
		log.Printf("AES: reading seller %s failed: %v", from, err)
		return
	}
	a.notice(ctx, to, Notice{Kind: noticeAES, Text: fmt.Sprintf("%s withdrew %d invoice%s", seller.Name, n, map[bool]string{true: "", false: "s"}[n == 1]), Link: "/aes", From: seller.Name}, false)
}

// listNotices is the company's latest notifications (limit: 15 unless asked, up to 100): the inbox, or with
// ?archived=1 the archived ones. The app filters by kind itself: notices from before kinds have none.
func (a *App) listNotices(c *gin.Context) {
	limit, good := listLimit(c, 100)
	if !good {
		return
	}
	filter := bson.M{"tid": tenant(c), "arch": bson.M{"$ne": true}}
	if c.Query("archived") == "1" {
		filter["arch"] = true
	}
	cur, err := a.db.Collection("notices").Find(c.Request.Context(), filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: 1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Notice{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d notifications", len(rows)), "data": rows})
}

// readNotices marks one notification read, or all of them when no id is sent.
func (a *App) readNotices(c *gin.Context) {
	var in struct {
		ID string `json:"id"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid notification", err)
		return
	}
	filter := bson.M{"tid": tenant(c), "read": bson.M{"$ne": true}}
	if in.ID != "" {
		filter["_id"] = in.ID
	}
	if _, err := a.db.Collection("notices").UpdateMany(c.Request.Context(), filter, bson.M{"$set": bson.M{"read": true}}); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Marked as read", nil)
}

// archiveNotices moves notifications out of the inbox (archived true; archiving reads them too) or back into it.
// ids picks them (up to 100); read: true with no ids archives every read one in the inbox.
func (a *App) archiveNotices(c *gin.Context) {
	var in struct {
		IDs      []string `json:"ids" binding:"max=100,dive,max=64"`
		Read     bool     `json:"read"`
		Archived bool     `json:"archived"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid notifications", err)
		return
	}
	filter := bson.M{"tid": tenant(c)}
	switch {
	case len(in.IDs) > 0:
		filter["_id"] = bson.M{"$in": in.IDs}
	case in.Read && in.Archived:
		filter["read"], filter["arch"] = true, bson.M{"$ne": true}
	default:
		fail(c, 400, "Pick the notifications to archive")
		return
	}
	set := bson.M{"arch": true, "read": true}
	update := bson.M{"$set": set}
	if !in.Archived {
		update = bson.M{"$unset": bson.M{"arch": ""}}
	}
	res, err := a.db.Collection("notices").UpdateMany(c.Request.Context(), filter, update)
	if err != nil {
		dbError(c, err)
		return
	}
	word := map[bool]string{true: "Archived", false: "Moved back to the inbox"}[in.Archived]
	ok(c, 200, fmt.Sprintf("%s %d notification%s", word, res.ModifiedCount, map[bool]string{true: "", false: "s"}[res.ModifiedCount == 1]), gin.H{"count": res.ModifiedCount})
}
