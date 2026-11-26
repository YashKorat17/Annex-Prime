package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"net/url"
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

// safetyTopics are the reports CARE_EMAIL gets a copy of.
var safetyTopics = []string{"fraud", "privacy"}

// linkInText finds a link's token (/s/, /c/ or a site's /w/), or a shop's own web address name, in what someone pasted;
// linkFilter checks it.
var linkInText = regexp.MustCompile(`/[scw]/([0-9a-z-]+)`)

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
	if filter := linkFilter(in.Link); filter != nil {
		var link Link
		if err = a.db.Collection("links").FindOne(ctx, filter).Decode(&link); err == nil {
			t.LinkID = link.ID
			t.LinkName = link.Name
			err = a.readCompany(ctx, link.TenantID, &company)
		}
	} else if slug := strings.ToLower(strings.TrimSpace(in.Company)); slug != "" {
		err = a.db.Collection("companies").FindOne(ctx, bson.M{"slug": slug}).Decode(&company)
	}
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "We could not find this business. Open this page from your link, or check its company ID.")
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
	a.syncShopCareTicket(ctx, t)
	if slices.Contains(safetyTopics, t.Topic) {
		a.recordShopSafety(ctx, t.LinkID, t.TenantID, "safety_report", "high", t.Name, c.ClientIP(), t.Code+" ("+t.Topic+"): "+shortText(t.Messages[0].Text, 120))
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
	a.syncShopCareTicket(c.Request.Context(), t)
	a.spawn("care notice", func() {
		noticeCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		a.notice(noticeCtx, t.TenantID, Notice{Kind: noticeCare, Text: t.Name+" replied on "+t.Code, Link: "/care", From: t.Name, Ref: t.Code}, false)
	})
	ok(c, 200, "Message sent", a.publicTicket(c.Request.Context(), t))
}

// checkLink says whether a pasted address is a genuine link of this app, and whose. Someone sent a look-alike
// site or a fake seller's message can check before typing a password or paying.
func (a *App) checkLink(c *gin.Context) {
	var in struct {
		Link string `json:"link"`
	}
	if c.ShouldBindJSON(&in) != nil || strings.TrimSpace(in.Link) == "" || len(in.Link) > 500 {
		fail(c, 400, "Paste the link you were sent")
		return
	}
	pasted := strings.TrimSpace(in.Link)
	// A real token on a look-alike site is the trap this is here to catch.
	host := ""
	if u, err := url.Parse(pasted); err == nil && u.Host != "" {
		if !a.ownHost(c, u.Host) {
			ok(c, 200, "Not our address", gin.H{"state": "other-site", "host": u.Host})
			return
		}
		host = u.Host
	}
	// /s/<token> opens on any of our addresses; a shop's own web address opens at its root.
	var filter bson.M
	if match := linkInText.FindStringSubmatch(pasted); match != nil {
		filter = linkFilter(match[1])
	} else if slug := a.hostSlug(host); slug != "" {
		filter = bson.M{"site": slug}
	}
	if filter == nil {
		ok(c, 200, "Unknown link", gin.H{"state": "unknown"})
		return
	}
	ctx := c.Request.Context()
	var link Link
	err := a.db.Collection("links").FindOne(ctx, filter).Decode(&link)
	if errors.Is(err, mongo.ErrNoDocuments) {
		ok(c, 200, "Unknown link", gin.H{"state": "unknown"})
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	var company Company
	if err = a.readCompany(ctx, link.TenantID, &company); err != nil {
		dbError(c, err)
		return
	}
	// The GSTIN is cut short: enough to compare with a bill, not enough to copy.
	gstin := ""
	if len(company.GSTIN) == 15 {
		gstin = company.GSTIN[:2] + "•••••••••" + company.GSTIN[11:]
	}
	ok(c, 200, "Link checked", gin.H{"state": link.state(time.Now()), "type": link.Type, "expiresAt": link.ExpiresAt, "seller": gin.H{"name": company.Name, "city": company.City, "state": company.State, "gstin": gstin}})
}

// ownHost: an address this app answers on, a shop's own web address among them.
func (a *App) ownHost(c *gin.Context, host string) bool {
	if strings.EqualFold(host, c.Request.Host) || a.hostSlug(host) != "" {
		return true
	}
	return slices.ContainsFunc(a.cfg.Origins, func(origin string) bool {
		u, err := url.Parse(origin)
		return err == nil && strings.EqualFold(u.Host, host)
	})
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
	a.syncShopCareTicket(ctx, t)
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
	a.syncShopCareTicket(c.Request.Context(), t)
	ok(c, 200, t.Code+" updated", t)
}

// safetyReport is the company's view of what is open to the outside: links that never end or end soon,
// reports waiting, and wrong sign-ins on its links in the last 30 days.
func (a *App) safetyReport(c *gin.Context) {
	if !requireWrite(c, "customers") {
		return
	}
	ctx, now := c.Request.Context(), time.Now().UTC()
	cur, err := a.db.Collection("links").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetLimit(2000))
	if err != nil {
		dbError(c, err)
		return
	}
	links := []Link{}
	if err = cur.All(ctx, &links); err != nil {
		dbError(c, err)
		return
	}
	var shops, accounts, stopped, noEnd, endingSoon int64
	for _, l := range links {
		if l.state(now) != "active" {
			stopped++
			continue
		}
		if l.Type == "shop" {
			shops++
		} else {
			accounts++
		}
		if l.ExpiresAt == nil {
			noEnd++
		} else if l.ExpiresAt.Before(now.Add(7 * 24 * time.Hour)) {
			endingSoon++
		}
	}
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
	refused := bson.M{"tid": tenant(c), "entity": "links", "action": "link sign-in refused", "at": bson.M{"$gte": now.AddDate(0, 0, -30)}}
	tries, err := a.db.Collection("audit").CountDocuments(ctx, refused)
	if err != nil {
		dbError(c, err)
		return
	}
	cur, err = a.db.Collection("audit").Find(ctx, refused, options.Find().SetProjection(bson.M{"at": 1, "ip": 1, "detail": 1}).SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(20))
	if err != nil {
		dbError(c, err)
		return
	}
	var recent []struct {
		At     time.Time `bson:"at" json:"at"`
		IP     string    `bson:"ip" json:"ip"`
		Detail string    `bson:"detail" json:"detail"`
	}
	if err = cur.All(ctx, &recent); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Safety report", gin.H{"shopLinks": shops, "customerLinks": accounts, "stopped": stopped, "noEnd": noEnd, "endingSoon": endingSoon, "waiting": waiting, "safety": safety, "refused": tries, "recent": recent})
}
