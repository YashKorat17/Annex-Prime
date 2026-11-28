package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"regexp"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Customer care: a public page where anyone can report a problem to a business and follow the answer with
// a private tracking address, and check whether a link they were sent is genuine. The team answers under
// Customer care in the app. A report of fraud or misused data also goes to CARE_EMAIL, because the business
// may be what it is about, and the business should not be the only one to read it.

var careTopics = []string{"bill", "order", "payment", "account", "fraud", "privacy", "other"}

// tokenPattern is a tracking or share token: 128 random bits.
var tokenPattern = regexp.MustCompile(`^[0-9a-f]{32}$`)

func newToken() string { return randomToken()[:32] }

// safetyTopics are the reports CARE_EMAIL gets a copy of.
var safetyTopics = []string{"fraud", "privacy"}

const maxTicketMessages = 100

// publicURL is the app's first address, for links in emails.
func (a *App) publicURL() string { return strings.TrimRight(a.cfg.Origins[0], "/") }

// openTicket starts a report from the public page. It reaches the business whose link it came from, or whose
// company ID was typed; there is no account behind it, so the tracking address is the only key.
func (a *App) openTicket(c *gin.Context) {
	var in struct {
		Link    string `json:"link"`
		Company string `json:"company"`
		Topic   string `json:"topic"`
		Name    string `json:"name"`
		Phone   string `json:"phone"`
		Email   string `json:"email"`
		Text    string `json:"text"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid report", err)
		return
	}
	in.Name, in.Phone, in.Email, in.Text = titleWords(in.Name), strings.TrimSpace(in.Phone), strings.ToLower(strings.TrimSpace(in.Email)), strings.TrimSpace(in.Text)
	switch {
	case !slices.Contains(careTopics, in.Topic):
		fail(c, 400, "Choose what this is about")
		return
	case len(in.Name) < 2 || len(in.Name) > 100:
		fail(c, 400, "Enter your name")
		return
	case in.Phone == "" && in.Email == "":
		fail(c, 400, "Enter a phone number or an email, so the business can reach you")
		return
	case in.Phone != "" && !validPhone(in.Phone):
		fail(c, 400, "Enter a valid phone number")
		return
	case in.Email != "" && !validEmail(in.Email):
		fail(c, 400, "Enter a valid email")
		return
	case len(in.Text) < 10 || len(in.Text) > 2000:
		fail(c, 400, "Tell us what happened in 10–2,000 characters")
		return
	}
	ctx := c.Request.Context()
	now := time.Now().UTC().Truncate(time.Millisecond)
	t := Ticket{ID: uuid.NewString(), Track: newToken(), Topic: in.Topic, Status: "open", Name: in.Name, Phone: in.Phone, Email: in.Email, CreatedAt: now, UpdatedAt: now}
	t.Code = "CARE-" + strings.ToUpper(t.ID[:8])
	t.Messages = []TicketMessage{{ID: uuid.NewString(), From: "customer", By: in.Name, Text: in.Text, At: now}}
	var company Company
	err := mongo.ErrNoDocuments
	if slug := strings.ToLower(strings.TrimSpace(in.Company)); slug != "" {
		err = a.db.Collection("companies").FindOne(ctx, bson.M{"slug": slug}).Decode(&company)
	}
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "We could not find this business. Check its company ID.")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	t.TenantID = company.ID
	if _, err = a.db.Collection("tickets").InsertOne(ctx, t); err != nil {
		dbError(c, err)
		return
	}
	a.spawn("care notice", func() {
		noticeCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		text := "New customer care report " + t.Code + " from " + t.Name
		a.notice(noticeCtx, t.TenantID, Notice{Kind: noticeCare, Text: text, Link: "/care", From: t.Name, Ref: t.Code}, false)
		a.mailCompany(t.TenantID, "New customer care report "+t.Code, text+":\r\n\r\n"+in.Text+"\r\n\r\nAnswer it in AnnexOne under Customer care.\r\n")
		if a.cfg.CareEmail != "" && slices.Contains(safetyTopics, t.Topic) {
			body := fmt.Sprintf("Business: %s (%s)\r\nTopic: %s\r\nFrom: %s, %s %s\r\n\r\n%s\r\n", company.Name, company.Slug, t.Topic, t.Name, t.Phone, t.Email, in.Text)
			if e := a.mail(a.cfg.CareEmail, "Customer safety report "+t.Code, body); e != nil {
				log.Printf("care email for %s failed: %v", t.Code, e)
			}
		}
	})
	ok(c, 201, "Report "+t.Code+" sent", gin.H{"code": t.Code, "track": t.Track})
}

// publicTicket is a ticket as the person who raised it sees it.
func (a *App) publicTicket(ctx context.Context, t Ticket) gin.H {
	seller := ""
	var company Company
	if err := a.readCompany(ctx, t.TenantID, &company); err == nil {
		seller = company.Name
	}
	return gin.H{"code": t.Code, "topic": t.Topic, "status": t.Status, "name": t.Name, "messages": t.Messages, "seller": seller, "createdAt": t.CreatedAt}
}

// findTicket finds a ticket by its tracking code, answering alike for a bad code and an unknown one.
func (a *App) findTicket(c *gin.Context) (Ticket, bool) {
	var t Ticket
	err := mongo.ErrNoDocuments
	if tokenPattern.MatchString(c.Param("track")) {
		err = a.db.Collection("tickets").FindOne(c.Request.Context(), bson.M{"trk": c.Param("track")}).Decode(&t)
	}
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "We could not find this report. Check the address you were given.")
		return t, false
	}
	if err != nil {
		dbError(c, err)
		return t, false
	}
	return t, true
}

func (a *App) showTicket(c *gin.Context) {
	if t, found := a.findTicket(c); found {
		ok(c, 200, t.Code, a.publicTicket(c.Request.Context(), t))
	}
}

// pushMessage adds a message unless the ticket is full. A person writing again reopens a resolved ticket.
func (a *App) pushMessage(ctx context.Context, filter bson.M, m TicketMessage, status string) (bool, error) {
	res, err := a.db.Collection("tickets").UpdateOne(ctx, merge(filter, bson.M{fmt.Sprintf("msgs.%d", maxTicketMessages-1): bson.M{"$exists": false}}), bson.M{"$push": bson.M{"msgs": m}, "$set": bson.M{"status": status, "u_at": m.At}})
	if err != nil {
		return false, err
	}
	return res.ModifiedCount == 1, nil
}

// answerTicket adds the customer's reply from their tracking page.
func (a *App) answerTicket(c *gin.Context) {
	t, found := a.findTicket(c)
	if !found {
		return
	}
	var in struct {
		Text string `json:"text"`
	}
	if c.ShouldBindJSON(&in) != nil || len(strings.TrimSpace(in.Text)) < 2 || len(in.Text) > 2000 {
		fail(c, 400, "Write a message of up to 2,000 characters")
		return
	}
	m := TicketMessage{ID: uuid.NewString(), From: "customer", By: t.Name, Text: strings.TrimSpace(in.Text), At: time.Now().UTC().Truncate(time.Millisecond)}
	added, err := a.pushMessage(c.Request.Context(), bson.M{"_id": t.ID}, m, "open")
	if err != nil {
		dbError(c, err)
		return
	}
	if !added {
		fail(c, 422, "This report is full. Please start a new one.")
		return
	}
	t.Messages, t.Status = append(t.Messages, m), "open"
	a.spawn("care notice", func() {
		noticeCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		a.notice(noticeCtx, t.TenantID, Notice{Kind: noticeCare, Text: t.Name+" replied on "+t.Code, Link: "/care", From: t.Name, Ref: t.Code}, false)
	})
	ok(c, 200, "Message sent", a.publicTicket(c.Request.Context(), t))
}

// listTickets is the team's list, newest first.
// listTickets: GET /care?limit=, newest first (15 unless asked, up to 500).
func (a *App) listTickets(c *gin.Context) {
	if !requireWrite(c, "customers") {
		return
	}
	limit, good := listLimit(c, 500)
	if !good {
		return
	}
	cur, err := a.db.Collection("tickets").Find(c.Request.Context(), bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Ticket{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, fmt.Sprintf("%d reports", len(rows)), rows)
}

// replyTicket answers a customer, and emails them the tracking address when they gave an email.
func (a *App) replyTicket(c *gin.Context) {
	if !requireWrite(c, "customers") {
		return
	}
	var in struct {
		Text string `json:"text"`
	}
	if c.ShouldBindJSON(&in) != nil || len(strings.TrimSpace(in.Text)) < 2 || len(in.Text) > 2000 {
		fail(c, 400, "Write a reply of up to 2,000 characters")
		return
	}
	ctx := c.Request.Context()
	var t Ticket
	if err := a.db.Collection("tickets").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&t); err != nil {
		dbError(c, err)
		return
	}
	m := TicketMessage{ID: uuid.NewString(), From: "team", By: actor(c).Name, Text: strings.TrimSpace(in.Text), At: time.Now().UTC().Truncate(time.Millisecond)}
	added, err := a.pushMessage(ctx, bson.M{"_id": t.ID, "tid": tenant(c)}, m, "working")
	if err != nil {
		dbError(c, err)
		return
	}
	if !added {
		fail(c, 422, "This report is full; ask the customer to start a new one")
		return
	}
	t.Messages, t.Status = append(t.Messages, m), "working"
	if err = a.auditChange(ctx, c, "replied to report", "tickets", t.ID, t.Code, nil, map[string]any{"text": m.Text}); err != nil {
		log.Printf("activity log for %s failed: %v", t.Code, err)
	}
	if t.Email != "" {
		a.spawn("care reply email", func() {
			body := "There is a reply to your report " + t.Code + ":\r\n\r\n" + m.Text + "\r\n\r\nRead it and answer here: " + a.publicURL() + "/help/" + t.Track + "\r\n\r\nThis address is private to you; do not share it.\r\n"
			if e := a.mail(t.Email, "A reply to your report "+t.Code, body); e != nil {
				log.Printf("care reply email for %s failed: %v", t.Code, e)
			}
		})
	}
	ok(c, 200, "Reply sent", t)
}

// setTicketStatus marks a report open, being worked on or resolved.
func (a *App) setTicketStatus(c *gin.Context) {
	if !requireWrite(c, "customers") {
		return
	}
	var in struct {
		Status string `json:"status"`
	}
	if c.ShouldBindJSON(&in) != nil || !slices.Contains([]string{"open", "working", "resolved"}, in.Status) {
		fail(c, 400, "Choose open, working or resolved")
		return
	}
	var t Ticket
	err := a.db.Collection("tickets").FindOneAndUpdate(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c)}, bson.M{"$set": bson.M{"status": in.Status, "u_at": time.Now().UTC().Truncate(time.Millisecond)}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&t)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, t.Code+" updated", t)
}

// safetyReport is the company's view of customer care reports waiting.
func (a *App) safetyReport(c *gin.Context) {
	if !requireWrite(c, "customers") {
		return
	}
	ctx := c.Request.Context()
	tickets := a.db.Collection("tickets")
	waiting, err := tickets.CountDocuments(ctx, bson.M{"tid": tenant(c), "status": bson.M{"$ne": "resolved"}})
	if err != nil {
		dbError(c, err)
		return
	}
	safety, err := tickets.CountDocuments(ctx, bson.M{"tid": tenant(c), "status": bson.M{"$ne": "resolved"}, "topic": bson.M{"$in": safetyTopics}})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Safety report", gin.H{"waiting": waiting, "safety": safety})
}
