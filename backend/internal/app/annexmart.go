package app

import (
	"context"
	"net/url"
	"slices"
	"strings"
	"sync"
	"time"

	"annexprime/backend/internal/algorithms"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// AnnexMart (AM): the businesses' social side of AnnexOne (Profile, Reels, Messages), built on posts.go, reels.go,
// follows.go and chat.go. This file adds what goes around them:
//
//   - the verified badge: given or taken by the root account on the master console; the root account's own companies
//     (the one it registered and its firms) carry it always
//   - likes on posts and reels: one a business; a like warms a reel and teaches the liker's taste, as a share does
//   - blocking: a business blocked sees nothing of the blocker (profile, posts, reels, stories), cannot follow or
//     message it, and the blocker sees nothing of it; blocking ends follows both ways
//   - products on the profile: the ones the business ticks (Products → Show on my AnnexMart profile)
//   - a profile's contact details, to make it a customer in one step (rate-limited, as AES Find is)
//   - trending hashtags, for the reels page
//   - public profiles at /m/<slug>: anyone, signed in or not, and search engines, see a public profile, its posts,
//     reels and products (martpublic.go); a private one shows who it is and nothing else

const (
	maxLink      = 200
	trendDays    = 30
	trendingTags = 20
)

// rootTenants is the companies of the root account (and "user:<id>" of the root user, for firms it owns), kept a minute.
var rootCache struct {
	mu  sync.Mutex
	at  time.Time
	ids map[string]bool
}

func (a *App) rootTenants(ctx context.Context) map[string]bool {
	rootCache.mu.Lock()
	defer rootCache.mu.Unlock()
	if rootCache.ids != nil && time.Since(rootCache.at) < time.Minute {
		return rootCache.ids
	}
	ids := map[string]bool{}
	var users []struct {
		ID    string   `bson:"_id"`
		TID   string   `bson:"tid"`
		Firms []string `bson:"firms"`
	}
	if cur, err := a.db.Collection("users").Find(ctx, bson.M{"root": true}, options.Find().SetProjection(bson.M{"tid": 1, "firms": 1})); err == nil {
		_ = cur.All(ctx, &users)
	}
	for _, u := range users {
		ids[u.TID], ids["user:"+u.ID] = true, true
		for _, f := range u.Firms {
			ids[f] = true
		}
	}
	rootCache.ids, rootCache.at = ids, time.Now()
	return ids
}

// cleanLink is a profile's link: blank, or an http(s) address (https:// is added when none is typed).
func cleanLink(raw string) (string, bool) {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return "", true
	}
	if !strings.Contains(raw, "://") {
		raw = "https://" + raw
	}
	u, err := url.Parse(raw)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" || !strings.Contains(u.Host, ".") || len(raw) > maxLink || u.User != nil {
		return "", false
	}
	return u.String(), true
}

// blocksOf is who reader blocked and who blocked reader, each sorted.
func (a *App) blocksOf(ctx context.Context, reader string) (blocking, blockedBy []string, err error) {
	blocking, blockedBy = []string{}, []string{}
	if err = a.mart.Collection("biz_blocks").Distinct(ctx, "b", bson.M{"a": reader}).Decode(&blocking); err != nil {
		return
	}
	err = a.mart.Collection("biz_blocks").Distinct(ctx, "a", bson.M{"b": reader}).Decode(&blockedBy)
	slices.Sort(blocking)
	slices.Sort(blockedBy)
	return
}

// blockedEither says whether one of the two blocked the other.
func (a *App) blockedEither(ctx context.Context, x, y string) bool {
	n, err := a.mart.Collection("biz_blocks").CountDocuments(ctx, bson.M{"_id": bson.M{"$in": []string{x + "/" + y, y + "/" + x}}}, options.Count().SetLimit(1))
	return err == nil && n > 0
}

// blockBusiness: POST /posts/block/:tid. Follows between the two end; the other business is not told.
func (a *App) blockBusiness(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	ctx, me, other := c.Request.Context(), tenant(c), c.Param("tid")
	if _, err := uuid.Parse(other); err != nil || other == me {
		fail(c, 400, "Choose another business")
		return
	}
	cards, err := a.companyCards(ctx, []string{other})
	if err != nil || cards[other].ID == "" {
		fail(c, 404, "Business not found")
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err = a.mart.Collection("biz_blocks").UpdateOne(ctx, bson.M{"_id": me + "/" + other}, bson.M{"$setOnInsert": bson.M{"a": me, "b": other, "by": actor(c).ID, "at": now}}, options.UpdateOne().SetUpsert(true)); err != nil {
		dbError(c, err)
		return
	}
	if _, err = a.mart.Collection("follows").DeleteMany(ctx, bson.M{"_id": bson.M{"$in": []string{followID(me, other), followID(other, me)}}}); err != nil {
		dbError(c, err)
		return
	}
	_ = a.auditChange(ctx, c, "blocked a business", "posts", other, cards[other].Name, nil, nil)
	a.changed(me, "posts", "")
	a.changed(other, "posts", "")
	ok(c, 200, "You blocked "+cards[other].Name+": neither of you sees the other on AnnexMart", nil)
}

// unblockBusiness: DELETE /posts/block/:tid.
func (a *App) unblockBusiness(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	ctx, me, other := c.Request.Context(), tenant(c), c.Param("tid")
	if _, err := a.mart.Collection("biz_blocks").DeleteOne(ctx, bson.M{"_id": me + "/" + other}); err != nil {
		dbError(c, err)
		return
	}
	a.changed(me, "posts", "")
	a.changed(other, "posts", "")
	ok(c, 200, "Unblocked", nil)
}

// blockedList: GET /posts/blocked, the businesses this one blocked.
func (a *App) blockedList(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	ids := []string{}
	if err := a.mart.Collection("biz_blocks").Distinct(ctx, "b", bson.M{"a": me}).Decode(&ids); err != nil {
		dbError(c, err)
		return
	}
	cards, err := a.companyCards(ctx, ids)
	if err != nil {
		dbError(c, err)
		return
	}
	out := []companyCard{}
	for _, id := range ids {
		if card, found := cards[id]; found {
			out = append(out, card)
		}
	}
	ok(c, 200, "Blocked businesses", out)
}

// markLiked sets Liked on the posts this company likes.
func (a *App) markLiked(ctx context.Context, me string, posts []Post) error {
	if len(posts) == 0 || me == "" {
		return nil
	}
	ids := []string{}
	for _, p := range posts {
		ids = append(ids, p.ID+"/"+me)
	}
	liked := []string{}
	if err := a.mart.Collection("post_likes").Distinct(ctx, "pid", bson.M{"_id": bson.M{"$in": ids}}).Decode(&liked); err != nil {
		return err
	}
	for i := range posts {
		posts[i].Liked = slices.Contains(liked, posts[i].ID)
	}
	return nil
}

// likePost: POST /posts/:id/like (on) and DELETE (off): one like a business. Liking another's reel warms it and
// teaches this company's taste its hashtags and business, as a share does.
func (a *App) likePost(c *gin.Context) {
	if !canChat(actor(c).Role) {
		fail(c, 403, "Your role does not allow this action")
		return
	}
	p, found := a.visiblePost(c)
	if !found {
		return
	}
	ctx, me, now := c.Request.Context(), tenant(c), time.Now().UTC()
	on := c.Request.Method == "POST"
	key := p.ID + "/" + me
	delta := 0
	if on {
		res, err := a.mart.Collection("post_likes").UpdateOne(ctx, bson.M{"_id": key}, bson.M{"$setOnInsert": bson.M{"pid": p.ID, "tid": me, "owner": p.TenantID, "uid": actor(c).ID, "at": now}}, options.UpdateOne().SetUpsert(true))
		if err != nil {
			dbError(c, err)
			return
		}
		if res.UpsertedCount == 1 {
			delta = 1
		}
	} else {
		res, err := a.mart.Collection("post_likes").DeleteOne(ctx, bson.M{"_id": key})
		if err != nil {
			dbError(c, err)
			return
		}
		if res.DeletedCount == 1 {
			delta = -1
		}
	}
	if delta != 0 {
		inc := bson.M{"likes": delta}
		if delta > 0 && p.TenantID != me {
			inc["hot"] = algorithms.Heat(algorithms.WeightShare, now)
			learn := bson.M{"owners." + p.TenantID: algorithms.Heat(algorithms.WeightShare, now)}
			for _, t := range p.Tags {
				if tagWord.MatchString(t) {
					learn["tags."+t] = algorithms.Heat(algorithms.WeightShare, now)
				}
			}
			_, _ = a.mart.Collection("reel_taste").UpdateOne(ctx, bson.M{"_id": me}, bson.M{"$inc": learn}, options.UpdateOne().SetUpsert(true))
		}
		if _, err := a.mart.Collection("posts").UpdateOne(ctx, bson.M{"_id": p.ID}, bson.M{"$inc": inc}); err != nil {
			dbError(c, err)
			return
		}
		if delta > 0 && p.TenantID != me {
			cards, _ := a.companyCards(ctx, []string{me})
			if name := cards[me].Name; name != "" {
				a.notice(ctx, p.TenantID, Notice{Kind: noticeSocial, Text: name+" liked your "+map[bool]string{true: "reel", false: "post"}[p.Kind == "reel"], Link: "/profile", From: name}, false)
			}
		}
	}
	n := max(0, p.Likes+delta)
	ok(c, 200, map[bool]string{true: "Liked", false: "Like taken back"}[on], gin.H{"liked": on, "likes": n})
}

// profileProducts: GET /posts/profile/:tid/products, the products a business shows on its profile.
func (a *App) profileProducts(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	tid := c.Param("tid")
	if tid == "me" {
		tid = me
	}
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	if !x.sees(tid) {
		fail(c, 404, "Profile not found")
		return
	}
	out, err := a.shownProducts(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Products", out)
}

// martProduct is a product as a profile shows it.
type martProduct struct {
	ID       string   `json:"id"`
	Name     string   `json:"name"`
	Category string   `json:"category,omitempty"`
	Metal    string   `json:"metal,omitempty"`
	Purity   string   `json:"purity,omitempty"`
	Notes    string   `json:"notes,omitempty"`
	Images   []string `json:"images"`
	InStock  bool     `json:"inStock"`
}

func (a *App) shownProducts(ctx context.Context, tid string) ([]martProduct, error) {
	rows, err := a.findRecords(ctx, "products", bson.M{"tid": tid, "on_prof": true, "is_delete": bson.M{"$ne": true}}, options.Find().SetSort(bson.D{{Key: "u_at", Value: -1}}).SetLimit(200))
	if err != nil {
		return nil, err
	}
	out := []martProduct{}
	for _, p := range rows {
		stock := int64(0)
		for _, s := range p.Stocks {
			stock += s.WeightMg + s.Pieces
		}
		out = append(out, martProduct{ID: p.ID, Name: p.Name, Category: p.Category, Metal: string(p.Metal), Purity: p.Purity, Notes: p.Notes, Images: append([]string{}, p.Images...), InStock: stock > 0})
	}
	return out, nil
}

// profileContact: GET /posts/profile/:tid/contact, the business's details to make it a customer in one step: its
// name, phones, email, address, GSTIN and its owner's username (which links its invoices on AES).
func (a *App) profileContact(c *gin.Context) {
	ctx, me, tid := c.Request.Context(), tenant(c), c.Param("tid")
	if tid == me {
		fail(c, 400, "This is your own business")
		return
	}
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	if !x.sees(tid) {
		fail(c, 404, "Profile not found")
		return
	}
	var co Company
	if err = a.readCompany(ctx, tid, &co); err != nil {
		fail(c, 404, "Profile not found")
		return
	}
	uname := co.Username
	if uname == "" {
		var owner struct {
			Username string `bson:"uname"`
		}
		_ = a.db.Collection("users").FindOne(ctx, bson.M{"tid": tid, "role": "owner"}).Decode(&owner)
		uname = owner.Username
	}
	// A customer already made from it (its username or GSTIN) opens instead of a second one.
	existing := ""
	or := bson.A{}
	if uname != "" {
		or = append(or, bson.M{"uname": uname})
	}
	if co.GSTIN != "" {
		or = append(or, bson.M{"gstin": co.GSTIN})
	}
	if len(or) > 0 {
		var found struct {
			ID string `bson:"_id"`
		}
		if e := a.col("customers").FindOne(ctx, bson.M{"tid": me, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}, "$or": or}, options.FindOne().SetProjection(bson.M{"_id": 1})).Decode(&found); e == nil {
			existing = found.ID
		}
	}
	ok(c, 200, co.Name, gin.H{"name": co.Name, "phone": co.Phone, "email": co.Email, "address": co.Address, "city": co.City, "state": co.State, "pincode": co.Pincode, "gstin": co.GSTIN, "username": uname, "customerId": existing})
}

// trendingTags: GET /posts/trending, the hashtags most used on posts and reels this company may see in the last 30
// days, most first.
func (a *App) trendingTags(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	out, err := a.trending(ctx, x.visibleFilter())
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Trending hashtags", out)
}

func (a *App) trending(ctx context.Context, visible bson.M) ([]tagCount, error) {
	match := bson.M{"$and": bson.A{visible, bson.M{"kind": bson.M{"$in": []string{"image", "reel"}}, "at": bson.M{"$gt": time.Now().UTC().AddDate(0, 0, -trendDays)}, "tags.0": bson.M{"$exists": true}}}}
	cur, err := a.mart.Collection("posts").Aggregate(ctx, mongo.Pipeline{
		{{Key: "$match", Value: match}},
		{{Key: "$unwind", Value: "$tags"}},
		{{Key: "$group", Value: bson.M{"_id": "$tags", "n": bson.M{"$sum": 1}, "hot": bson.M{"$sum": "$hot"}}}},
		{{Key: "$sort", Value: bson.D{{Key: "n", Value: -1}, {Key: "hot", Value: -1}}}},
		{{Key: "$limit", Value: trendingTags}},
		{{Key: "$project", Value: bson.M{"tag": "$_id", "n": 1}}},
	})
	out := []tagCount{}
	if err == nil {
		err = cur.All(ctx, &out)
	}
	return out, err
}

// setVerified: PUT /root/companies/:tid/verified {verified}, the root account gives or takes a business's badge.
func (a *App) setVerified(c *gin.Context) {
	var in struct {
		Verified bool `json:"verified"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid badge", err)
		return
	}
	ctx, tid := c.Request.Context(), c.Param("tid")
	change := bson.M{"$set": bson.M{"verified": true, "verified_at": time.Now().UTC()}}
	if !in.Verified {
		change = bson.M{"$unset": bson.M{"verified": "", "verified_at": ""}}
	}
	res, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, change)
	if err != nil {
		dbError(c, err)
		return
	}
	if res.MatchedCount == 0 {
		fail(c, 404, "Company not found")
		return
	}
	_ = a.auditChange(ctx, c, map[bool]string{true: "gave the verified badge", false: "took the verified badge"}[in.Verified], "companies", tid, "", nil, nil)
	a.changed(tid, "posts", "")
	ok(c, 200, map[bool]string{true: "Verified badge given", false: "Verified badge taken off"}[in.Verified], gin.H{"verified": in.Verified})
}
