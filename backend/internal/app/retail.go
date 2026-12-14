package app

import (
	"context"
	"fmt"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Retail invoices have their own table (the "retail" collection, codes RTL-…): walk-in counter sales. A retail
// buyer is not part of the customer base, so a retail bill names its buyer on the bill itself (Name, BusinessName,
// Phones, City) and posts to no customer's balance. It is priced like a retail line bill (fine rate × (touch +
// wastage) + labour, a discount, GST within the state) and takes its stock when saved, as an issued invoice does.
// It is paid at the counter or later, in part or in full: each payment is kept on the bill (Pays), and what is
// still due stays on the bill (AmountPaise − PaidPaise), shown as paid, part paid or not paid. Retail invoices made
// before this table (invoices of type retail, with a customer) stay invoices.

// rupees writes paise as Indian rupees for a message: ₹12,34,567.50.
func rupees(paise int64) string {
	sign := ""
	if paise < 0 {
		sign, paise = "-", -paise
	}
	whole := strconv.FormatInt(paise/100, 10)
	if len(whole) > 3 { // the last three digits, then pairs
		head, parts := whole[:len(whole)-3], []string{whole[len(whole)-3:]}
		for len(head) > 2 {
			parts = append([]string{head[len(head)-2:]}, parts...)
			head = head[:len(head)-2]
		}
		if head != "" {
			parts = append([]string{head}, parts...)
		}
		whole = strings.Join(parts, ",")
	}
	return fmt.Sprintf("%s₹%s.%02d", sign, whole, paise%100)
}

// maxRetailPays is how many payments one retail bill holds.
const maxRetailPays = 50

// RetailPay is one payment taken on a retail bill: its rows (cash by method: Cash, UPI, Card…), the cash counter's
// notes and change, when, and who took it.
type RetailPay struct {
	ID          string      `bson:"id" json:"id"`
	Date        string      `bson:"date" json:"date"`
	Parts       []PayPart   `bson:"parts,omitempty" json:"parts"`
	AmountPaise int64       `bson:"amt" json:"amountPaise"`
	Cash        []NoteCount `bson:"cash,omitempty" json:"cash,omitempty"`
	ReturnPaise int64       `bson:"ret,omitempty" json:"returnPaise,omitempty"`
	By          string      `bson:"by,omitempty" json:"by,omitempty"`
	At          time.Time   `bson:"at" json:"at"`
}

// cleanRetail tidies a retail bill's buyer and fixes what a retail bill is: no customer, type retail, no due date;
// with tax or without (NoTax, the bill's own choice; Settings.RetailNoTax is where a new one starts). The buyer's name
// and at least one phone number are required; a business name and city are optional.
func cleanRetail(r *Record) error {
	r.Name, r.BusinessName, r.City, r.State = titleWords(r.Name), titleWords(r.BusinessName), titleWords(r.City), titleWords(r.State)
	if r.State != "" {
		st, known := stateOf(r.State)
		if !known {
			return businessError("State: choose the state from the list, or leave it blank")
		}
		r.State = st
	}
	r.Phones = cleanList(r.Phones)
	r.CustomerID, r.Type, r.DueDate, r.InvoiceID = "", "retail", "", ""
	if len(r.Name) < 2 || len(r.Name) > 160 {
		return businessError("Enter the buyer's name")
	}
	if len(r.Phones) == 0 {
		return businessError("Enter the buyer's phone number")
	}
	for _, phone := range r.Phones {
		if !validPhone(phone) {
			return businessError("Each phone number needs 7–15 digits; separate numbers with commas")
		}
	}
	return nil
}

// retailBill reads one of the company's retail bills for a payment change.
func (a *App) retailBill(ctx context.Context, c *gin.Context) (Record, error) {
	r, err := a.getRecord(ctx, tenant(c), "retail", c.Param("id"))
	if err != nil || r.IsDelete {
		return r, businessError("This retail bill was deleted")
	}
	return r, nil
}

// saveRetailPays writes a bill's payments and what they come to, checking nobody changed them meanwhile.
func (a *App) saveRetailPays(ctx context.Context, c *gin.Context, before Record, after *Record, action, detail string) error {
	after.PaidPaise = 0
	for _, p := range after.Pays {
		after.PaidPaise += p.AmountPaise
	}
	switch {
	case after.PaidPaise == 0:
		after.Status = "issued"
	case after.PaidPaise >= after.AmountPaise:
		after.Status = "paid"
	default:
		after.Status = "partial"
	}
	after.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
	res, err := a.col("retail").UpdateOne(ctx, bson.M{"_id": after.ID, "tid": tenant(c), "paid": held(before.PaidPaise)}, setFields(bson.M{"pays": after.Pays, "paid": after.PaidPaise, "status": after.Status, "u_at": after.UpdatedAt}))
	if err != nil {
		return err
	}
	if res.ModifiedCount != 1 {
		return businessError("The bill changed meanwhile; try again")
	}
	return a.auditChange(ctx, c, action, "retail", after.ID, after.Code+" · "+detail, before, *after)
}

// payRetail: POST /records/retail/:id/pay {date, parts: [{mode: "cash", amountPaise, method}], cash, returnPaise}
// takes a payment on a retail bill: cash, UPI, card or a mix, up to what the bill still owes. The cash counter's
// notes must equal the Cash rows plus the change given back.
func (a *App) payRetail(c *gin.Context) {
	if c.Param("kind") != "retail" {
		fail(c, 404, "Only a retail bill takes payment here")
		return
	}
	if !requireWrite(c, "retail") {
		return
	}
	var in struct {
		Date        string      `json:"date"`
		Parts       []PayPart   `json:"parts"`
		Cash        []NoteCount `json:"cash"`
		ReturnPaise int64       `json:"returnPaise"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid payment", err)
		return
	}
	if in.Date == "" {
		in.Date = time.Now().In(time.FixedZone("IST", 19800)).Format(time.DateOnly)
	}
	pay := RetailPay{ID: uuid.NewString(), Date: in.Date, Cash: in.Cash, ReturnPaise: in.ReturnPaise, By: actor(c).Name, At: time.Now().UTC().Truncate(time.Millisecond)}
	if _, err := time.Parse(time.DateOnly, in.Date); err != nil || len(in.Parts) < 1 || len(in.Parts) > 10 {
		fail(c, 400, "Enter the date and what the buyer paid")
		return
	}
	for _, p := range in.Parts {
		if p.Mode != "cash" || p.AmountPaise < 1 || p.AmountPaise > maxMoney || !slices.Contains(payMethods, p.Method) {
			fail(c, 400, "Each row needs an amount above zero and a method: "+strings.Join(payMethods, ", "))
			return
		}
		pay.Parts = append(pay.Parts, PayPart{Mode: "cash", AmountPaise: p.AmountPaise, Method: p.Method})
		pay.AmountPaise += p.AmountPaise
	}
	counter := Record{Parts: pay.Parts, Cash: pay.Cash, ReturnPaise: pay.ReturnPaise}
	if err := checkCounter(&counter); err != nil {
		operationError(c, err)
		return
	}
	pay.ReturnPaise = counter.ReturnPaise
	var after Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		before, e := a.retailBill(ctx, c)
		if e != nil {
			return e
		}
		if before.Status == "paid" || before.PaidPaise >= before.AmountPaise {
			return businessError(before.Code + " is paid in full")
		}
		if pay.AmountPaise > before.AmountPaise-before.PaidPaise {
			return businessError("The payment is more than the " + rupees(before.AmountPaise-before.PaidPaise) + " still due on " + before.Code)
		}
		if len(before.Pays) >= maxRetailPays {
			return businessError("A retail bill holds up to 50 payments")
		}
		after = before
		after.Pays = append(slices.Clone(before.Pays), pay)
		return a.saveRetailPays(ctx, c, before, &after, "retail payment", "paid "+rupees(pay.AmountPaise))
	})
	if err != nil {
		operationError(c, err)
		return
	}
	message := rupees(pay.AmountPaise) + " taken on " + after.Code
	if due := after.AmountPaise - after.PaidPaise; due > 0 {
		message += "; " + rupees(due) + " still due"
	} else {
		message += "; paid in full"
	}
	ok(c, 200, message, a.named(c.Request.Context(), after))
}

// unpayRetail: DELETE /records/retail/:id/pay/:pid takes back a payment entered by mistake; the bill owes it again.
func (a *App) unpayRetail(c *gin.Context) {
	if c.Param("kind") != "retail" {
		fail(c, 404, "Only a retail bill takes payment here")
		return
	}
	if !requireWrite(c, "retail") {
		return
	}
	var after Record
	var gone RetailPay
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		before, e := a.retailBill(ctx, c)
		if e != nil {
			return e
		}
		i := slices.IndexFunc(before.Pays, func(p RetailPay) bool { return p.ID == c.Param("pid") })
		if i < 0 {
			return businessError("This payment was already taken back")
		}
		gone = before.Pays[i]
		after = before
		after.Pays = slices.Delete(slices.Clone(before.Pays), i, i+1)
		return a.saveRetailPays(ctx, c, before, &after, "retail payment taken back", rupees(gone.AmountPaise)+" of "+gone.Date)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, rupees(gone.AmountPaise)+" taken back; "+after.Code+" owes it again", a.named(c.Request.Context(), after))
}
