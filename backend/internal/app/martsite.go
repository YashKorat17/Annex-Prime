package app

import (
	"context"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// AnnexMart's own address (Config.MartDomain, annexmart.anxme.in for one.anxme.in): the public AnnexMart pages as a site of
// their own, with no workspace and no sidebar. Its home is a feed of the newest posts and reels of public profiles, then
// /explore (businesses and hashtags), /reels, /tags/<tag>, /p/<post> and /<handle>, a business's profile. Nobody signs in
// there: liking, following, sharing and messaging take an AnnexOne account, so those buttons send the visitor to sign in
// or register at DOMAIN (martAuthRedirect), and come back to that business inside AnnexOne. hostGate opens only the public
// AnnexMart API on this address (martAPI). On the app's own address /m and below move here for good (301), so each page
// has one address for search engines.

const pageOfFeed = 12

// martFeed: GET /api/public/mart/feed?kind=reel&before=<time>, the newest posts and reels (or reels alone) of public
// profiles, a page at a time.
func (a *App) martFeed(c *gin.Context) {
	ctx := c.Request.Context()
	visible, err := a.publicFilter(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	and := bson.A{visible}
	if c.Query("kind") == "reel" || c.Query("kind") == "image" {
		and = append(and, bson.M{"kind": c.Query("kind")})
	}
	if before, e := time.Parse(time.RFC3339Nano, c.Query("before")); e == nil {
		and = append(and, bson.M{"at": bson.M{"$lt": before}})
	}
	items, err := a.findPosts(ctx, bson.M{"$and": and}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(pageOfFeed+1))
	if err != nil {
		dbError(c, err)
		return
	}
	next := ""
	if len(items) > pageOfFeed {
		items = items[:pageOfFeed]
		next = items[len(items)-1].At.Format(time.RFC3339Nano)
	}
	owners := []string{}
	for _, p := range items {
		owners = append(owners, p.TenantID)
	}
	cards, err := a.companyCards(ctx, owners)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Feed", gin.H{"items": publicPosts(items, cards), "next": next})
}

// martPostByID is one post or reel of a public profile, with its business.
func (a *App) martPostByID(ctx context.Context, id string) (Post, companyCard, error) {
	var p Post
	if id == "" || len(id) > 64 {
		return p, companyCard{}, mongo.ErrNoDocuments
	}
	if err := a.db.Collection("posts").FindOne(ctx, bson.M{"_id": id, "kind": bson.M{"$in": []string{"image", "reel"}}}).Decode(&p); err != nil {
		return p, companyCard{}, err
	}
	private, err := a.privateProfiles(ctx)
	if err != nil {
		return p, companyCard{}, err
	}
	if has(private, p.TenantID) {
		return p, companyCard{}, mongo.ErrNoDocuments
	}
	cards, err := a.companyCards(ctx, []string{p.TenantID})
	if err != nil {
		return p, companyCard{}, err
	}
	card, found := cards[p.TenantID]
	if !found || card.Slug == "" {
		return p, companyCard{}, mongo.ErrNoDocuments
	}
	return publicPosts([]Post{p}, cards)[0], card, nil
}

// martPost: GET /api/public/mart/p/:id, one post or reel and its business.
func (a *App) martPost(c *gin.Context) {
	p, card, err := a.martPostByID(c.Request.Context(), c.Param("id"))
	if err != nil {
		fail(c, 404, "This post is not there any more")
		return
	}
	ok(c, 200, "Post", gin.H{"post": p, "company": card})
}

// martPages moves the app's /m pages to AnnexMart's own address and sends signing in and registering on AnnexMart's
// address to the app; true when it answered.
func (a *App) martPages(c *gin.Context, clean string) bool {
	if a.onMart(c) {
		switch clean {
		case "/login", "/register", "/forgot-password":
			target := a.appBase(c) + clean
			if c.Request.URL.RawQuery != "" {
				target += "?" + c.Request.URL.RawQuery
			}
			c.Redirect(http.StatusFound, target)
			return true
		}
		return false
	}
	if a.cfg.Domain == "" || a.onMaster(c) || (clean != "/m" && !strings.HasPrefix(clean, "/m/")) {
		return false
	}
	target := a.martOrigin(c) + cmpOr(strings.TrimPrefix(clean, "/m"), "/")
	if q := c.Request.URL.Query(); len(q) > 0 {
		target += "?" + url.Values(q).Encode()
	}
	c.Redirect(http.StatusMovedPermanently, target)
	return true
}

// appBase is the app's own address seen from AnnexMart's: https://<DOMAIN>, or the same port on localhost in development.
func (a *App) appBase(c *gin.Context) string {
	if a.cfg.Domain != "" {
		return "https://" + a.cfg.Domain
	}
	scheme := "http"
	if c.Request.TLS != nil || c.GetHeader("X-Forwarded-Proto") == "https" {
		scheme = "https"
	}
	return scheme + "://" + strings.Replace(c.Request.Host, a.cfg.MartDomain, "localhost", 1)
}
