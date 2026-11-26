package app

import (
	"context"
	"fmt"
	"log"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Comments on a shopping link's products: a buyer leaves a name, up to five stars and a few words under a product, and
// everyone opening a link with that product reads them, with the business's reply. A comment is a product's, so it
// shows on every link of the business that holds the product. The team reads them all under Links → Comments, answers,
// hides or deletes them; a link can turn comments off (Link.NoComments). A comment from a visitor signed in with a
// customer ID or an AnnexOne account is marked verified.

// LinkComment is one buyer's comment on a product.
type LinkComment struct {
	ID          string     `bson:"_id" json:"id"`
	TenantID    string     `bson:"tid" json:"-"`
	LinkID      string     `bson:"lnk" json:"linkId"`
	LinkName    string     `bson:"lnk_n,omitempty" json:"linkName,omitempty"`
	ProductID   string     `bson:"pro" json:"productId"`
	ProductName string     `bson:"pro_n,omitempty" json:"productName,omitempty"`
	Name        string     `bson:"name" json:"name"`
	Stars       int        `bson:"stars,omitempty" json:"stars"`
	Text        string     `bson:"text" json:"text"`
	Verified    bool       `bson:"ok,omitempty" json:"verified"`
	Reply       string     `bson:"re,omitempty" json:"reply,omitempty"`
	RepliedAt   *time.Time `bson:"re_at,omitempty" json:"repliedAt,omitempty"`
	Hidden      bool       `bson:"hid,omitempty" json:"hidden,omitempty"`
	At          time.Time  `bson:"at" json:"at"`
}

const maxProductComments = 100

// commentCounts gives each product on a link its count of visible comments and their stars on average.
func (a *App) commentCounts(ctx context.Context, tid string, products []shopProduct) {
	if len(products) == 0 {
		return
	}
	ids, at := make([]string, len(products)), map[string]int{}
	for i, p := range products {
		ids[i], at[p.ID] = p.ID, i
	}
	cur, err := a.db.Collection("link_comments").Aggregate(ctx, bson.A{
		bson.M{"$match": bson.M{"tid": tid, "pro": bson.M{"$in": ids}, "hid": bson.M{"$ne": true}}},
		bson.M{"$group": bson.M{"_id": "$pro", "n": bson.M{"$sum": 1}, "stars": bson.M{"$avg": bson.M{"$cond": bson.A{bson.M{"$gt": bson.A{"$stars", 0}}, "$stars", nil}}}}},
	})
	if err != nil {
		log.Printf("counting comments failed: %v", err)
		return
	}
	var rows []struct {
		ID    string   `bson:"_id"`
		N     int      `bson:"n"`
		Stars *float64 `bson:"stars"`
	}
	if cur.All(ctx, &rows) != nil {
		return
	}
	for _, r := range rows {
		p := &products[at[r.ID]]
		p.Comments = r.N
		if r.Stars != nil {
			p.Stars = int64(*r.Stars*10 + 0.5)
		}
	}
}

// onLink checks that the route's product is on the link and the link takes comments.
func (a *App) onLink(c *gin.Context) (Link, Record, bool) {
	link, company := c.MustGet("link").(Link), c.MustGet("company").(Company)
	if link.Type != "shop" || link.NoComments {
		fail(c, 404, "This page takes no comments")
		return link, Record{}, false
	}
	rows, err := a.findRecords(c.Request.Context(), "products", merge(shopFilter(link, company), bson.M{"_id": c.Param("product")}), options.Find().SetLimit(1))
	if err != nil {
		dbError(c, err)
		return link, Record{}, false
	}
	if len(rows) == 0 {
		fail(c, 404, "This product is not on this page")
		return link, Record{}, false
	}
	return link, rows[0], true
}

// productComments: GET /api/public/links/:token/comments/:product, the product's visible comments, newest first.
func (a *App) productComments(c *gin.Context) {
	link, p, found := a.onLink(c)
	if !found {
		return
	}
	ctx := c.Request.Context()
	rows := []LinkComment{}
	cur, err := a.db.Collection("link_comments").Find(ctx, bson.M{"tid": link.TenantID, "pro": p.ID, "hid": bson.M{"$ne": true}}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(maxProductComments))
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	// A visitor reads the comment, its stars, who and when, and the reply; never the link it came from.
	for i := range rows {
		rows[i].LinkID, rows[i].LinkName, rows[i].ProductName = "", "", ""
	}
	ok(c, 200, fmt.Sprintf("%d comments", len(rows)), rows)
}

// addLinkComment: POST /api/public/links/:token/comments/:product {name, stars, text}.
func (a *App) addLinkComment(c *gin.Context) {
	link, p, found := a.onLink(c)
	if !found {
		return
	}
	var in struct {
		Name  string `json:"name"`
		Stars int    `json:"stars"`
		Text  string `json:"text"`
	}
	if c.ShouldBindJSON(&in) != nil {
		fail(c, 400, "Write your name and a comment")
		return
	}
	in.Name, in.Text = titleWords(in.Name), strings.TrimSpace(in.Text)
	switch {
	case utf8.RuneCountInString(in.Name) < 2 || utf8.RuneCountInString(in.Name) > 60:
		fail(c, 400, "Enter your name, 2 to 60 letters")
		return
	case utf8.RuneCountInString(in.Text) < 3 || utf8.RuneCountInString(in.Text) > 1000 || strings.Count(in.Text, "\n") > 15:
		fail(c, 400, "Write a comment of 3 to 1,000 characters")
		return
	case in.Stars < 0 || in.Stars > 5:
		fail(c, 400, "Give 1 to 5 stars, or none")
		return
	}
	ctx := c.Request.Context()
	// A product takes at most 30 comments a day, so a script cannot bury the real ones.
	if n, e := a.bump(ctx, "annexprime:link-comments:"+p.ID+":"+time.Now().UTC().Format(time.DateOnly), 24*time.Hour); e != nil || n > 30 {
		fail(c, 429, "This product has taken many comments today; try again tomorrow")
		return
	}
	v := a.linkVisit(c, link)
	m := LinkComment{ID: uuid.NewString(), TenantID: link.TenantID, LinkID: link.ID, LinkName: link.Name, ProductID: p.ID, ProductName: p.Name, Name: in.Name, Stars: in.Stars, Text: in.Text, Verified: v != nil, At: time.Now().UTC().Truncate(time.Millisecond)}
	if _, err := a.db.Collection("link_comments").InsertOne(ctx, m); err != nil {
		dbError(c, err)
		return
	}
	a.visitorAudit(c, link.TenantID, m.Name, "commented on a product", "links", link.ID, p.Name+" on "+link.Name)
	a.shopChanged(link.TenantID)
	a.spawn("comment notice", func() {
		noticeCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		a.notice(noticeCtx, link.TenantID, Notice{Kind: noticeComment, Text: m.Name+" commented on "+p.Name+" ("+link.Name+"): "+shortText(m.Text, 80), Link: "/links?tab=comments", From: m.Name, Ref: link.Name}, false)
	})
	m.LinkID, m.LinkName, m.ProductName = "", "", ""
	ok(c, 201, "Thank you for your comment", m)
}

// listComments: GET /api/link-comments, the newest 500 comments on the company's products, hidden ones too.
func (a *App) listComments(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	ctx := c.Request.Context()
	rows := []LinkComment{}
	cur, err := a.db.Collection("link_comments").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(500))
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, fmt.Sprintf("%d comments", len(rows)), rows)
}

// answerComment: PATCH /api/link-comments/:id {reply} answers a comment (blank takes the answer away), {hidden} hides
// or shows it.
func (a *App) answerComment(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	var in struct {
		Reply  *string `json:"reply"`
		Hidden *bool   `json:"hidden"`
	}
	if c.ShouldBindJSON(&in) != nil || (in.Reply == nil && in.Hidden == nil) {
		fail(c, 400, "Reply to the comment, or hide or show it")
		return
	}
	set, unset := bson.M{}, bson.M{}
	if in.Reply != nil {
		r := strings.TrimSpace(*in.Reply)
		if utf8.RuneCountInString(r) > 1000 {
			fail(c, 400, "Keep the reply to 1,000 characters")
			return
		}
		if r == "" {
			unset["re"], unset["re_at"] = "", ""
		} else {
			set["re"], set["re_at"] = r, time.Now().UTC().Truncate(time.Millisecond)
		}
	}
	if in.Hidden != nil {
		set["hid"] = *in.Hidden
	}
	update := bson.M{}
	if len(set) > 0 {
		update["$set"] = set
	}
	if len(unset) > 0 {
		update["$unset"] = unset
	}
	ctx := c.Request.Context()
	res, err := a.db.Collection("link_comments").UpdateOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}, update)
	if err != nil {
		dbError(c, err)
		return
	}
	if res.MatchedCount == 0 {
		fail(c, 404, "This comment is not there any more")
		return
	}
	words := "Reply saved"
	if in.Hidden != nil {
		words = map[bool]string{true: "Comment hidden from buyers", false: "Comment shown to buyers"}[*in.Hidden]
	}
	_ = a.auditChange(ctx, c, "answered link comment", "link_comments", c.Param("id"), words, nil, nil)
	a.shopChanged(tenant(c))
	ok(c, 200, words, nil)
}

// deleteComment: DELETE /api/link-comments/:id.
func (a *App) deleteComment(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	ctx := c.Request.Context()
	var m LinkComment
	if err := a.db.Collection("link_comments").FindOneAndDelete(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&m); err != nil {
		fail(c, 404, "This comment is not there any more")
		return
	}
	_ = a.auditChange(ctx, c, "deleted link comment", "link_comments", m.ID, m.Name+" on "+m.ProductName, m, nil)
	a.shopChanged(tenant(c))
	ok(c, 200, "Comment deleted", nil)
}
