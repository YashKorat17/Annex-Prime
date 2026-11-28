package app

import (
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
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Problem reports: anyone signed in tells AnnexOne about a problem with the app, from the Report a problem button on
// Customer care. The root account reads and answers them in its root console; the company follows the answer on
// Customer care → Problems. A suspended account can still report one. Owners and admins see every report of their
// company, everyone else their own.

var problemTopics = []string{"bug", "data", "slow", "print", "account", "plan", "idea", "other"}

// Problem is one report to AnnexOne.
type Problem struct {
	ID        string          `bson:"_id,omitempty" json:"id"`
	TenantID  string          `bson:"tid,omitempty" json:"-"`
	Code      string          `bson:"code,omitempty" json:"code"`
	Topic     string          `bson:"topic,omitempty" json:"topic"`
	Status    string          `bson:"status,omitempty" json:"status"` // open, working or resolved
	UserID    string          `bson:"uid,omitempty" json:"-"`
	By        string          `bson:"by,omitempty" json:"by"`
	Email     string          `bson:"email,omitempty" json:"email"`
	Company   string          `bson:"co,omitempty" json:"company"`
	Slug      string          `bson:"slug,omitempty" json:"slug"`
	Page      string          `bson:"page,omitempty" json:"page"`
	Device    string          `bson:"dev_n,omitempty" json:"device"`
	Version   string          `bson:"ver,omitempty" json:"version"`
	Messages  []TicketMessage `bson:"msgs,omitempty" json:"messages"`
	CreatedAt time.Time       `bson:"c_at,omitempty" json:"createdAt"`
	UpdatedAt time.Time       `bson:"u_at,omitempty" json:"updatedAt"`
}

// rootUser is the root account of the server.
func (a *App) rootUser(ctx context.Context) (User, error) {
	var u User
	err := a.db.Collection("users").FindOne(ctx, bson.M{"root": true}, options.FindOne().SetProjection(bson.M{"pwd_h": 0})).Decode(&u)
	return u, err
}

// mineOnly: the reports a person reads, their company's (owner, admin) or their own.
func mineOnly(c *gin.Context) bson.M {
	filter := bson.M{"tid": tenant(c)}
	if u := actor(c); u.Role != "owner" && u.Role != "admin" {
		filter["uid"] = u.ID
	}
	return filter
}

// reportProblem: POST /problems {topic, text, page}, a new report to AnnexOne.
func (a *App) reportProblem(c *gin.Context) {
	var in struct {
		Topic   string `json:"topic"`
		Text    string `json:"text"`
		Page    string `json:"page"`
		Version string `json:"version"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid report", err)
		return
	}
	in.Text = strings.TrimSpace(in.Text)
	switch {
	case !slices.Contains(problemTopics, in.Topic):
		fail(c, 400, "Choose what the problem is about")
		return
	case len(in.Text) < 10 || len(in.Text) > 3000:
		fail(c, 400, "Tell us what happened in 10–3,000 characters")
		return
	}
	ctx, u := c.Request.Context(), actor(c)
	var company Company
	if err := a.readCompany(ctx, tenant(c), &company); err != nil {
		dbError(c, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	p := Problem{ID: uuid.NewString(), TenantID: tenant(c), Topic: in.Topic, Status: "open", UserID: u.ID, By: u.Name, Email: u.Email, Company: company.Name, Slug: company.Slug,
		Page: shortText(in.Page, 200), Device: deviceName(c.Request.UserAgent()), Version: shortText(in.Version, 30), CreatedAt: now, UpdatedAt: now}
	p.Code = "PRB-" + strings.ToUpper(p.ID[:8])
	p.Messages = []TicketMessage{{ID: uuid.NewString(), From: "user", By: u.Name, Text: in.Text, At: now}}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("problems").InsertOne(ctx, p); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "reported a problem", "problems", p.ID, p.Code+" · "+p.Topic, nil, map[string]any{"topic": p.Topic, "text": in.Text})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.spawn("problem notice", func() {
		noticeCtx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		if root, e := a.rootUser(noticeCtx); e == nil {
			a.notice(noticeCtx, root.TenantID, Notice{Kind: noticeProblem, Text: "New problem report "+p.Code+" from "+p.Company, Link: "/root?tab=problems", From: p.Company, Ref: p.Code}, false)
			a.changed(root.TenantID, "root", "")
		}
		if a.cfg.CareEmail != "" {
			body := fmt.Sprintf("Company: %s (%s)\r\nFrom: %s <%s>\r\nTopic: %s\r\nPage: %s\r\nDevice: %s, app %s\r\n\r\n%s\r\n\r\nAnswer it in AnnexOne's root console.\r\n", p.Company, p.Slug, p.By, p.Email, p.Topic, p.Page, p.Device, p.Version, in.Text)
			if e := a.mail(a.cfg.CareEmail, "Problem report "+p.Code+" from "+shortText(p.Company, 80), body); e != nil {
				log.Printf("problem email for %s failed: %v", p.Code, e)
			}
		}
	})
	ok(c, 201, "Report "+p.Code+" sent to AnnexOne. Its answer shows under Customer care → Problems.", p)
}

// listProblems: GET /problems?limit=, the company's reports to AnnexOne (or the person's own), newest first.
func (a *App) listProblems(c *gin.Context) {
	limit, good := listLimit(c, 200)
	if !good {
		return
	}
	cur, err := a.db.Collection("problems").Find(c.Request.Context(), mineOnly(c), options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Problem{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, fmt.Sprintf("%d problem reports", len(rows)), rows)
}

// addProblemMessage: POST /problems/:id {text}, more about a report; it opens again if it was resolved.
func (a *App) addProblemMessage(c *gin.Context) {
	var in struct {
		Text string `json:"text"`
	}
	if c.ShouldBindJSON(&in) != nil || len(strings.TrimSpace(in.Text)) < 2 || len(in.Text) > 3000 {
		fail(c, 400, "Write up to 3,000 characters")
		return
	}
	filter := mineOnly(c)
	filter["_id"] = c.Param("id")
	u := actor(c)
	m := TicketMessage{ID: uuid.NewString(), From: "user", By: u.Name, Text: strings.TrimSpace(in.Text), At: time.Now().UTC().Truncate(time.Millisecond)}
	p, err := a.pushProblem(c.Request.Context(), filter, m, "open")
	if err != nil {
		problemError(c, err)
		return
	}
	a.spawn("problem notice", func() {
		noticeCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if root, e := a.rootUser(noticeCtx); e == nil {
			a.notice(noticeCtx, root.TenantID, Notice{Kind: noticeProblem, Text: p.Company+" wrote more on "+p.Code, Link: "/root?tab=problems", From: p.Company, Ref: p.Code}, false)
			a.changed(root.TenantID, "root", "")
		}
	})
	ok(c, 200, "Sent to AnnexOne", p)
}

var errProblemFull = businessError("This report is full; start a new one")

func problemError(c *gin.Context, err error) {
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "No such problem report")
		return
	}
	operationError(c, err)
}

// pushProblem adds a message to a report and sets its status, up to maxTicketMessages messages.
func (a *App) pushProblem(ctx context.Context, filter bson.M, m TicketMessage, status string) (Problem, error) {
	var p Problem
	full := bson.M{}
	for k, v := range filter {
		full[k] = v
	}
	full[fmt.Sprintf("msgs.%d", maxTicketMessages-1)] = bson.M{"$exists": false}
	err := a.db.Collection("problems").FindOneAndUpdate(ctx, full, bson.M{"$push": bson.M{"msgs": m}, "$set": bson.M{"status": status, "u_at": m.At}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&p)
	if errors.Is(err, mongo.ErrNoDocuments) {
		if n, e := a.db.Collection("problems").CountDocuments(ctx, filter); e == nil && n > 0 {
			return p, errProblemFull
		}
	}
	return p, err
}

// rootProblems: GET /root/problems?status=&q=, every company's reports, those waiting first.
func (a *App) rootProblems(c *gin.Context) {
	filter := bson.M{}
	switch st := c.Query("status"); st {
	case "":
	case "waiting":
		filter["status"] = bson.M{"$ne": "resolved"}
	case "open", "working", "resolved":
		filter["status"] = st
	default:
		fail(c, 400, "Status is waiting, open, working or resolved")
		return
	}
	cur, err := a.db.Collection("problems").Find(c.Request.Context(), filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(500))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Problem{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	if q := strings.ToLower(strings.TrimSpace(c.Query("q"))); q != "" {
		rows = slices.DeleteFunc(rows, func(p Problem) bool {
			text := p.Code + " " + p.Company + " " + p.Slug + " " + p.By + " " + p.Email
			if len(p.Messages) > 0 {
				text += " " + p.Messages[0].Text
			}
			return !strings.Contains(strings.ToLower(text), q)
		})
	}
	slices.SortStableFunc(rows, func(x, y Problem) int { return boolInt(x.Status == "resolved") - boolInt(y.Status == "resolved") })
	ok(c, 200, fmt.Sprintf("%d problem reports", len(rows)), rows)
}

func boolInt(b bool) int {
	if b {
		return 1
	}
	return 0
}

// answerProblem: PATCH /root/problems/:id {text}, root's answer; the company hears of it and the reporter gets it by email.
func (a *App) answerProblem(c *gin.Context) {
	var in struct {
		Text string `json:"text"`
	}
	if c.ShouldBindJSON(&in) != nil || len(strings.TrimSpace(in.Text)) < 2 || len(in.Text) > 3000 {
		fail(c, 400, "Write an answer of up to 3,000 characters")
		return
	}
	m := TicketMessage{ID: uuid.NewString(), From: "root", By: "AnnexOne", Text: strings.TrimSpace(in.Text), At: time.Now().UTC().Truncate(time.Millisecond)}
	p, err := a.pushProblem(c.Request.Context(), bson.M{"_id": c.Param("id")}, m, "working")
	if err != nil {
		problemError(c, err)
		return
	}
	if err = a.auditChange(c.Request.Context(), c, "answered problem report", "problems", p.ID, p.Code+" · "+p.Company, nil, map[string]any{"text": m.Text}); err != nil {
		log.Printf("activity log for %s failed: %v", p.Code, err)
	}
	a.spawn("problem answer", func() {
		noticeCtx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		a.notice(noticeCtx, p.TenantID, Notice{Kind: noticeProblem, Text: "AnnexOne answered your problem report "+p.Code, Link: "/care?tab=problems", From: "AnnexOne", Ref: p.Code}, false)
		a.changed(p.TenantID, "problems", "")
		if p.Email != "" {
			body := "AnnexOne answered your problem report " + p.Code + ":\r\n\r\n" + m.Text + "\r\n\r\nRead it and answer in AnnexOne under Customer care, Problems: " + a.publicURL() + "/care?tab=problems\r\n"
			if e := a.mail(p.Email, "AnnexOne answered "+p.Code, body); e != nil {
				log.Printf("problem answer email for %s failed: %v", p.Code, e)
			}
		}
	})
	ok(c, 200, "Answer sent to "+p.Company, p)
}

// setProblemStatus: PATCH /root/problems/:id {status}.
func (a *App) setProblemStatus(c *gin.Context) {
	var in struct {
		Status string `json:"status"`
	}
	if c.ShouldBindJSON(&in) != nil || !slices.Contains([]string{"open", "working", "resolved"}, in.Status) {
		fail(c, 400, "Choose open, working or resolved")
		return
	}
	var p Problem
	err := a.db.Collection("problems").FindOneAndUpdate(c.Request.Context(), bson.M{"_id": c.Param("id")}, bson.M{"$set": bson.M{"status": in.Status, "u_at": time.Now().UTC().Truncate(time.Millisecond)}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&p)
	if err != nil {
		problemError(c, err)
		return
	}
	if err = a.auditChange(c.Request.Context(), c, "updated problem report", "problems", p.ID, p.Code+" · "+in.Status, nil, map[string]any{"status": in.Status}); err != nil {
		log.Printf("activity log for %s failed: %v", p.Code, err)
	}
	a.changed(p.TenantID, "problems", "")
	ok(c, 200, p.Code+" is "+map[string]string{"open": "open", "working": "in progress", "resolved": "resolved"}[in.Status], p)
}
