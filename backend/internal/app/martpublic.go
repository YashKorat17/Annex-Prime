package app

import (
	"context"
	"encoding/json"
	"html"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Public AnnexMart: what anyone sees without signing in, and what search engines index (annexmart.go).
//
//	/m                 the directory: businesses, trending hashtags and the latest reels of public profiles
//	/m/<slug>          a business's profile (its company ID): posts, reels and its products; a private one shows only
//	                   who it is
//	/m/tags/<tag>      the posts and reels of public profiles with a hashtag
//
// The pages are the public app's (frontend public/mart), served with their title, description, canonical address,
// Open Graph tags and JSON-LD written into the page by the API (seoPage), and with the profile's text in a noscript
// block, so a crawler reads them without running scripts. /sitemap.xml lists every public profile; /robots.txt keeps
// crawlers off the workspace. A business blocked by another is nothing to it here either only when signed in: the
// public pages know no reader.

const pageOfMart = 24

var slugWord = regexp.MustCompile(`^[a-z0-9](?:[a-z0-9-]{0,38}[a-z0-9])?$`)

// martCompany is a public profile by its slug; private says it shows only who it is.
func (a *App) martCompany(ctx context.Context, slug string) (card companyCard, settings ProfileSettings, private bool, err error) {
	slug = strings.ToLower(strings.TrimSpace(slug))
	if !slugWord.MatchString(slug) {
		return card, settings, false, mongo.ErrNoDocuments
	}
	var co struct {
		ID string `bson:"_id"`
	}
	if err = a.db.Collection("companies").FindOne(ctx, bson.M{"slug": slug, "del_at": bson.M{"$exists": false}}, options.FindOne().SetProjection(bson.M{"_id": 1})).Decode(&co); err != nil {
		return
	}
	cards, err := a.companyCards(ctx, []string{co.ID})
	if err != nil {
		return
	}
	card = cards[co.ID]
	if settings, err = a.profileSettings(ctx, co.ID); err != nil {
		return
	}
	return card, settings, settings.Private, nil
}

// publicPosts are posts as the public reads them: no view counts, no story parts.
func publicPosts(ps []Post, cards map[string]companyCard) []Post {
	for i := range ps {
		ps[i] = ps[i].shown("")
		card := cards[ps[i].TenantID]
		ps[i].Company, ps[i].Logo, ps[i].City, ps[i].Verified = card.Name, card.Logo, card.City, card.Verified
		ps[i].Liked, ps[i].Slug = false, card.Slug
	}
	return ps
}

// publicFilter: posts and reels of profiles that are not private.
func (a *App) publicFilter(ctx context.Context) (bson.M, error) {
	private, err := a.privateProfiles(ctx)
	if err != nil {
		return nil, err
	}
	return bson.M{"tid": bson.M{"$nin": private}, "kind": bson.M{"$in": []string{"image", "reel"}}}, nil
}

// martHome: GET /api/public/mart, the directory.
func (a *App) martHome(c *gin.Context) {
	ctx := c.Request.Context()
	visible, err := a.publicFilter(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	reels, err := a.findPosts(ctx, bson.M{"$and": bson.A{visible, bson.M{"kind": "reel"}}}, options.Find().SetSort(bson.D{{Key: "hot", Value: -1}, {Key: "at", Value: -1}}).SetLimit(pageOfMart))
	if err != nil {
		dbError(c, err)
		return
	}
	tags, err := a.trending(ctx, visible)
	if err != nil {
		dbError(c, err)
		return
	}
	businesses, err := a.martBusinesses(ctx, "")
	if err != nil {
		dbError(c, err)
		return
	}
	owners := []string{}
	for _, p := range reels {
		owners = append(owners, p.TenantID)
	}
	cards, err := a.companyCards(ctx, owners)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "AnnexMart", gin.H{"reels": publicPosts(reels, cards), "tags": tags, "businesses": businesses})
}

// martBusinesses: public profiles, most followed first, or by name, handle or city for q.
func (a *App) martBusinesses(ctx context.Context, q string) ([]businessCard, error) {
	private, err := a.privateProfiles(ctx)
	if err != nil {
		return nil, err
	}
	filter := bson.M{"_id": bson.M{"$nin": private}, "del_at": bson.M{"$exists": false}, "slug": bson.M{"$exists": true, "$ne": ""}}
	if q = strings.TrimSpace(q); q != "" {
		pattern := regexMeta.ReplaceAllString(q, `\$0`)
		handle := regexMeta.ReplaceAllString(strings.TrimPrefix(strings.ToLower(q), "@"), `\$0`)
		filter["$or"] = bson.A{bson.M{"name": bson.M{"$regex": pattern, "$options": "i"}}, bson.M{"slug": bson.M{"$regex": "^" + handle}}, bson.M{"city": bson.M{"$regex": "^" + pattern, "$options": "i"}}}
	}
	ids := []string{}
	var rows []struct {
		ID string `bson:"_id"`
	}
	cur, err := a.db.Collection("companies").Find(ctx, filter, options.Find().SetProjection(bson.M{"_id": 1}).SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(300))
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	if err != nil {
		return nil, err
	}
	for _, r := range rows {
		ids = append(ids, r.ID)
	}
	counts := map[string]int64{}
	cur, err = a.db.Collection("follows").Aggregate(ctx, mongo.Pipeline{{{Key: "$match", Value: bson.M{"b": bson.M{"$in": ids}}}}, {{Key: "$group", Value: bson.M{"_id": "$b", "n": bson.M{"$sum": 1}}}}})
	var top []struct {
		ID string `bson:"_id"`
		N  int64  `bson:"n"`
	}
	if err == nil {
		err = cur.All(ctx, &top)
	}
	if err != nil {
		return nil, err
	}
	for _, t := range top {
		counts[t.ID] = t.N
	}
	cards, err := a.companyCards(ctx, ids)
	if err != nil {
		return nil, err
	}
	out := []businessCard{}
	for _, id := range ids {
		if card, found := cards[id]; found {
			out = append(out, businessCard{companyCard: card, Followers: counts[id]})
		}
	}
	slices.SortStableFunc(out, func(x, y businessCard) int { return int(y.Followers - x.Followers) })
	if len(out) > 60 {
		out = out[:60]
	}
	return out, nil
}

// martSearch: GET /api/public/mart/search?q=.
func (a *App) martSearch(c *gin.Context) {
	q := c.Query("q")
	if len([]rune(q)) > 60 {
		fail(c, 400, "Search with up to 60 characters")
		return
	}
	out, err := a.martBusinesses(c.Request.Context(), q)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Businesses", out)
}

// martProfile: GET /api/public/mart/u/:slug?kind=image|reel&before=<time>.
func (a *App) martProfile(c *gin.Context) {
	ctx := c.Request.Context()
	card, settings, private, err := a.martCompany(ctx, c.Param("slug"))
	if err != nil {
		fail(c, 404, "Profile not found")
		return
	}
	followers, following, err := a.followCounts(ctx, card.ID)
	if err != nil {
		dbError(c, err)
		return
	}
	counts := map[string]int64{}
	for _, k := range []string{"image", "reel"} {
		if counts[k], err = a.db.Collection("posts").CountDocuments(ctx, bson.M{"tid": card.ID, "kind": k}); err != nil {
			dbError(c, err)
			return
		}
	}
	head := gin.H{"company": card, "bio": settings.Bio, "link": settings.Link, "private": private, "followers": followers, "following": following, "posts": counts["image"], "reels": counts["reel"], "items": []Post{}, "next": "", "tags": []tagCount{}, "products": 0}
	if private {
		ok(c, 200, card.Name, head)
		return
	}
	filter := bson.M{"tid": card.ID, "kind": bson.M{"$in": []string{"image", "reel"}}}
	if k := c.Query("kind"); k == "image" || k == "reel" {
		filter["kind"] = k
	}
	if t := strings.ToLower(strings.TrimPrefix(c.Query("tag"), "#")); t != "" && tagWord.MatchString(t) {
		filter["tags"] = t
	}
	if before, e := time.Parse(time.RFC3339Nano, c.Query("before")); e == nil {
		filter["at"] = bson.M{"$lt": before}
	}
	items, err := a.findPosts(ctx, filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetLimit(pageOfMart+1))
	if err != nil {
		dbError(c, err)
		return
	}
	if len(items) > pageOfMart {
		items = items[:pageOfMart]
		head["next"] = items[len(items)-1].At.Format(time.RFC3339Nano)
	}
	tags := []tagCount{}
	cur, err := a.db.Collection("post_tags").Find(ctx, bson.M{"tid": card.ID}, options.Find().SetSort(bson.D{{Key: "n", Value: -1}, {Key: "tag", Value: 1}}).SetLimit(15))
	if err == nil {
		err = cur.All(ctx, &tags)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	shown, err := a.col("products").CountDocuments(ctx, bson.M{"tid": card.ID, "on_prof": true, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		dbError(c, err)
		return
	}
	head["items"], head["tags"], head["products"] = publicPosts(items, map[string]companyCard{card.ID: card}), tags, shown
	c.Header("Cache-Control", "public, max-age=60")
	ok(c, 200, card.Name, head)
}

// martProducts: GET /api/public/mart/u/:slug/products.
func (a *App) martProducts(c *gin.Context) {
	ctx := c.Request.Context()
	card, _, private, err := a.martCompany(ctx, c.Param("slug"))
	if err != nil || private {
		fail(c, 404, "Profile not found")
		return
	}
	out, err := a.shownProducts(ctx, card.ID)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Products", out)
}

// martTag: GET /api/public/mart/tags/:tag?before=.
func (a *App) martTag(c *gin.Context) {
	ctx := c.Request.Context()
	tag := strings.ToLower(strings.TrimPrefix(c.Param("tag"), "#"))
	if !tagWord.MatchString(tag) {
		fail(c, 400, "A hashtag is letters, digits and underscores")
		return
	}
	visible, err := a.publicFilter(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	filter := bson.M{"$and": bson.A{visible, bson.M{"tags": tag}}}
	if before, e := time.Parse(time.RFC3339Nano, c.Query("before")); e == nil {
		filter["$and"] = append(filter["$and"].(bson.A), bson.M{"at": bson.M{"$lt": before}})
	}
	items, err := a.findPosts(ctx, filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(pageOfMart+1))
	if err != nil {
		dbError(c, err)
		return
	}
	next := ""
	if len(items) > pageOfMart {
		items = items[:pageOfMart]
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
	ok(c, 200, "#"+tag, gin.H{"tag": tag, "items": publicPosts(items, cards), "next": next})
}

// martMedia: GET /api/public/mart/media/:id/:n (?size=thumb), a file of a public profile's post or reel.
func (a *App) martMedia(c *gin.Context) {
	ctx := c.Request.Context()
	var p Post
	if err := a.db.Collection("posts").FindOne(ctx, bson.M{"_id": c.Param("id"), "kind": bson.M{"$in": []string{"image", "reel"}}}).Decode(&p); err != nil {
		fail(c, 404, "Not found")
		return
	}
	private, err := a.privateProfiles(ctx)
	if err != nil || has(private, p.TenantID) {
		fail(c, 404, "Not found")
		return
	}
	i, err := strconv.Atoi(c.Param("n"))
	if err != nil || i < 0 || i >= len(p.Media) {
		fail(c, 404, "Not found")
		return
	}
	m := p.Media[i]
	file, kind := m.Path, m.Type
	if c.Query("size") == "thumb" && m.Thumb != "" {
		file, kind = m.Thumb, m.ThumbType
	}
	if !validUpload(p.TenantID, file) {
		fail(c, 404, "Not found")
		return
	}
	f, err := a.openUpload(file)
	if err != nil {
		fail(c, 404, "The file is missing from storage")
		return
	}
	defer f.Close()
	c.Header("Content-Type", kind)
	c.Header("Cache-Control", "public, max-age=3600")
	http.ServeContent(c.Writer, c.Request, "", p.At, f)
}

// martImage: GET /api/public/mart/u/:slug/images/:id: the business's logo, or a photo of a product it shows on its profile.
func (a *App) martImage(c *gin.Context) {
	ctx := c.Request.Context()
	card, _, private, err := a.martCompany(ctx, c.Param("slug"))
	if err != nil {
		fail(c, 404, "Not found")
		return
	}
	id := c.Param("id")
	if id == "logo" {
		id = card.Logo
	} else if private {
		fail(c, 404, "Not found")
		return
	} else if n, e := a.col("products").CountDocuments(ctx, bson.M{"tid": card.ID, "on_prof": true, "imgs": id, "is_delete": bson.M{"$ne": true}}, options.Count().SetLimit(1)); e != nil || n == 0 {
		fail(c, 404, "Not found")
		return
	}
	var img Image
	if id == "" || a.db.Collection("images").FindOne(ctx, bson.M{"_id": id, "tid": card.ID}).Decode(&img) != nil {
		fail(c, 404, "Not found")
		return
	}
	f, kind, err := a.openImage(img, c.Query("size") == "thumb")
	if err != nil {
		fail(c, 404, "Not found")
		return
	}
	defer f.Close()
	c.Header("Content-Type", kind)
	c.Header("Cache-Control", "public, max-age=86400")
	http.ServeContent(c.Writer, c.Request, "", img.CreatedAt, f)
}

// siteBase is the public address of the site: https://<DOMAIN>, or the request's own.
func (a *App) siteBase(c *gin.Context) string {
	if a.cfg.Domain != "" {
		return "https://" + a.cfg.Domain
	}
	scheme := "http"
	if c.Request.TLS != nil || c.GetHeader("X-Forwarded-Proto") == "https" {
		scheme = "https"
	}
	return scheme + "://" + c.Request.Host
}

// robots: GET /robots.txt. The workspace and the API stay out of search; the site and AnnexMart are in.
func (a *App) robots(c *gin.Context) {
	c.Header("Content-Type", "text/plain; charset=utf-8")
	if a.onMaster(c) {
		c.String(200, "User-agent: *\nDisallow: /\n")
		return
	}
	// AnnexMart's own address is all public pages; its API is the public profiles' files.
	if a.onMart(c) {
		c.String(200, "User-agent: *\nAllow: /\nAllow: /api/public/mart/\nDisallow: /api/\nSitemap: "+a.martOrigin(c)+"/sitemap.xml\n")
		return
	}
	c.String(200, "User-agent: *\nAllow: /$\nAllow: /plans\nAllow: /downloads\nAllow: /privacy\nAllow: /terms\nAllow: /m\nAllow: /api/public/mart/\nDisallow: /api/\nDisallow: /login\nDisallow: /register\nDisallow: /s/\nDisallow: /c/\nDisallow: /t/\nDisallow: /pay/\nSitemap: "+a.siteBase(c)+"/sitemap.xml\n")
}

// sitemap: GET /sitemap.xml, the site's pages and every public AnnexMart profile.
func (a *App) sitemap(c *gin.Context) {
	if a.onMaster(c) {
		fail(c, 404, "Not found")
		return
	}
	ctx, base := c.Request.Context(), a.siteBase(c)
	private, _ := a.privateProfiles(ctx)
	var rows []struct {
		Slug string    `bson:"slug"`
		At   time.Time `bson:"c_at"`
	}
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$nin": private}, "slug": bson.M{"$exists": true, "$ne": ""}, "del_at": bson.M{"$exists": false}}, options.Find().SetProjection(bson.M{"slug": 1, "c_at": 1}).SetLimit(45000))
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	var b strings.Builder
	b.WriteString(`<?xml version="1.0" encoding="UTF-8"?>` + "\n" + `<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">` + "\n")
	// AnnexMart's pages are on its own address (martBase) and listed in its own sitemap; the app's lists its site pages,
	// and AnnexMart's too only where they are its /m (development, no domain).
	pages, profiles := []string{"/", "/plans", "/downloads"}, ""
	switch {
	case a.onMart(c):
		base, pages, profiles = a.martOrigin(c), []string{"/", "/explore", "/reels"}, a.martOrigin(c)+"/"
	case a.cfg.Domain == "":
		pages, profiles = append(pages, "/m"), base+"/m/"
	}
	for _, p := range pages {
		b.WriteString("<url><loc>" + html.EscapeString(base+p) + "</loc></url>\n")
	}
	for _, r := range rows {
		if profiles == "" {
			break
		}
		b.WriteString("<url><loc>" + html.EscapeString(profiles+r.Slug) + "</loc><changefreq>daily</changefreq></url>\n")
	}
	b.WriteString("</urlset>\n")
	c.Header("Content-Type", "application/xml; charset=utf-8")
	c.String(200, b.String())
}

// seoHead is what one page says of itself to search engines and link previews.
type seoHead struct {
	Title, Description, Canonical, Image, Kind string
	NoIndex                                    bool
	LD                                         any
	Body                                       string // HTML for the noscript block, already escaped
}

var indexCache struct {
	mu   sync.Mutex
	at   time.Time
	page string
}

// indexPage is the built app's index.html, read once a minute.
func (a *App) indexPage() (string, error) {
	indexCache.mu.Lock()
	defer indexCache.mu.Unlock()
	if indexCache.page != "" && time.Since(indexCache.at) < time.Minute {
		return indexCache.page, nil
	}
	raw, err := os.ReadFile(filepath.Join(a.cfg.StaticDir, "index.html"))
	if err != nil {
		return "", err
	}
	indexCache.page, indexCache.at = string(raw), time.Now()
	return indexCache.page, nil
}

// martPrefix is the path a request names within AnnexMart ("/" its home) and true, or false when it is no AnnexMart page:
// on AnnexMart's own address every path is (but files: a last part with a dot), on the app's address /m and below.
func (a *App) martPrefix(c *gin.Context, clean string) (string, bool) {
	switch {
	case a.onMaster(c):
		return "", false
	case a.onMart(c):
		if last := clean[strings.LastIndex(clean, "/")+1:]; strings.Contains(last, ".") || strings.HasPrefix(clean, "/assets/") {
			return "", false
		}
		return clean, true
	case clean == "/m":
		return "/", true
	case strings.HasPrefix(clean, "/m/"):
		return clean[2:], true
	}
	return "", false
}

// martOrigin is AnnexMart's own address (https://annexmart.<domain>), or the request's own outside production.
func (a *App) martOrigin(c *gin.Context) string {
	if a.cfg.Domain != "" {
		return "https://" + a.cfg.MartDomain
	}
	if a.onMart(c) {
		scheme := "http"
		if c.Request.TLS != nil || c.GetHeader("X-Forwarded-Proto") == "https" {
			scheme = "https"
		}
		return scheme + "://" + c.Request.Host
	}
	return a.siteBase(c)
}

// martBase is where AnnexMart's pages start: its own address, or <the app>/m when it has none (development).
func (a *App) martBase(c *gin.Context) string {
	if a.cfg.Domain != "" || a.onMart(c) {
		return a.martOrigin(c)
	}
	return a.siteBase(c) + "/m"
}

// martReserved are AnnexMart's own pages; a business handle never names one (a profile's address is /<handle>).
var martReserved = map[string]bool{"explore": true, "reels": true, "tags": true, "p": true}

// seoPage serves AnnexMart's pages (home, explore, reels, a hashtag, a post, a profile) with their head written in;
// false when the path is none of them.
func (a *App) seoPage(c *gin.Context, clean string) bool {
	rest, mart := a.martPrefix(c, clean)
	if !mart {
		return false
	}
	parts := strings.Split(strings.Trim(rest, "/"), "/")
	ctx, base, origin := c.Request.Context(), a.martBase(c), a.martOrigin(c)
	if !a.onMart(c) {
		origin = a.siteBase(c)
	}
	head := seoHead{Title: "AnnexMart · Jewellery businesses, their reels and products", Description: "Discover gold, silver and jewellery businesses on AnnexMart: their posts, reels, hashtags and products.", Canonical: base + "/", Kind: "website", Image: origin + "/brand.svg"}
	switch {
	case len(parts) == 1 && (parts[0] == "" || parts[0] == "explore"):
		if parts[0] == "explore" {
			head.Title, head.Canonical = "Explore · AnnexMart", base+"/explore"
		}
		head.Body = "<h1>AnnexMart</h1><p>" + html.EscapeString(head.Description) + "</p>"
		if list, err := a.martBusinesses(ctx, ""); err == nil {
			head.Body += "<ul>"
			for _, b := range list {
				head.Body += `<li><a href="` + html.EscapeString(base+"/"+b.Slug) + `">` + html.EscapeString(b.Name) + "</a> " + html.EscapeString(strings.Join(cleanList([]string{b.City, b.State}), ", ")) + "</li>"
			}
			head.Body += "</ul>"
		}
	case len(parts) == 1 && parts[0] == "reels":
		head.Title, head.Description, head.Canonical = "Reels · AnnexMart", "Short videos of new designs from jewellery businesses on AnnexMart.", base+"/reels"
		head.Body = "<h1>Reels</h1><p>" + html.EscapeString(head.Description) + "</p>"
	case len(parts) == 2 && parts[0] == "tags" && tagWord.MatchString(strings.ToLower(parts[1])):
		tag := strings.ToLower(parts[1])
		head.Title, head.Description, head.Canonical = "#"+tag+" · AnnexMart", "Posts and reels with #"+tag+" from businesses on AnnexMart.", base+"/tags/"+tag
		head.Body = "<h1>#" + html.EscapeString(tag) + "</h1><p>" + html.EscapeString(head.Description) + "</p>"
	case len(parts) == 2 && parts[0] == "p":
		p, card, err := a.martPostByID(ctx, parts[1])
		if err != nil {
			head.Title, head.NoIndex, head.Body = "Post not found · AnnexMart", true, "<h1>Post not found</h1>"
			break
		}
		what := map[bool]string{true: "Reel", false: "Post"}[p.Kind == "reel"]
		head.Title = card.Name + " on AnnexMart: " + firstLine(cmpString(p.Caption, what))
		head.Description = firstLine(cmpString(p.Caption, what+" by "+card.Name+" on AnnexMart."))
		head.Canonical, head.Kind = base+"/p/"+p.ID, "article"
		if len(p.Media) > 0 && p.Media[0].Thumb != "" {
			head.Image = origin + "/api/public/mart/media/" + p.ID + "/0?size=thumb"
		} else if len(p.Media) > 0 && !isVideo(p.Media[0].Type) {
			head.Image = origin + "/api/public/mart/media/" + p.ID + "/0"
		}
		head.LD = map[string]any{"@context": "https://schema.org", "@type": "SocialMediaPosting", "headline": head.Title, "datePublished": p.At.Format(time.RFC3339), "url": head.Canonical,
			"author": map[string]any{"@type": "Organization", "name": card.Name, "url": base + "/" + card.Slug}, "image": head.Image}
		head.Body = "<h1>" + html.EscapeString(card.Name) + "</h1><p>" + html.EscapeString(p.Caption) + "</p>"
	case len(parts) == 1 && !martReserved[parts[0]]:
		card, settings, private, err := a.martCompany(ctx, parts[0])
		if err != nil {
			head.Title, head.NoIndex, head.Body = "Profile not found · AnnexMart", true, "<h1>Profile not found</h1>"
			break
		}
		place := strings.Join(cleanList([]string{card.City, card.State}), ", ")
		head.Title = card.Name + " (@" + card.Slug + ") · AnnexMart"
		head.Canonical = base + "/" + card.Slug
		head.Kind = "profile"
		head.Description = settings.Bio
		if head.Description == "" {
			head.Description = card.Name + strings.TrimSuffix(" in "+place, " in ") + " on AnnexMart: posts, reels and products."
		}
		if card.Logo != "" {
			head.Image = origin + "/api/public/mart/u/" + card.Slug + "/images/logo"
		}
		head.NoIndex = private
		ld := map[string]any{"@context": "https://schema.org", "@type": "Organization", "name": card.Name, "url": head.Canonical, "description": head.Description}
		if card.Logo != "" {
			ld["logo"] = head.Image
		}
		if place != "" {
			ld["address"] = map[string]any{"@type": "PostalAddress", "addressLocality": card.City, "addressRegion": card.State, "addressCountry": "IN"}
		}
		if settings.Link != "" {
			ld["sameAs"] = []string{settings.Link}
		}
		head.LD = ld
		head.Body = "<h1>" + html.EscapeString(card.Name) + "</h1><p>@" + html.EscapeString(card.Slug) + " · " + html.EscapeString(place) + "</p><p>" + html.EscapeString(settings.Bio) + "</p>"
		if !private {
			posts, _ := a.findPosts(ctx, bson.M{"tid": card.ID, "kind": bson.M{"$in": []string{"image", "reel"}}}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(12))
			head.Body += "<ul>"
			for _, p := range posts {
				what := map[bool]string{true: "Reel", false: "Post"}[p.Kind == "reel"]
				head.Body += `<li><a href="` + html.EscapeString(base+"/p/"+p.ID) + `">` + what + "</a>: " + html.EscapeString(firstLine(cmpString(p.Caption, card.Name))) + "</li>"
			}
			head.Body += "</ul>"
		}
	default:
		head.Title, head.NoIndex = "Not found · AnnexMart", true
	}
	page, err := a.indexPage()
	if err != nil {
		return false
	}
	c.Header("Content-Type", "text/html; charset=utf-8")
	c.String(200, withHead(page, head))
	return true
}

func cmpString(a, b string) string {
	if strings.TrimSpace(a) != "" {
		return a
	}
	return b
}

// firstLine is the first line of a text, at most 160 characters.
func firstLine(s string) string {
	s, _, _ = strings.Cut(strings.TrimSpace(s), "\n")
	if r := []rune(s); len(r) > 160 {
		s = string(r[:160]) + "…"
	}
	return s
}

var titleTag = regexp.MustCompile(`(?s)<title>.*?</title>`)
var descriptionTag = regexp.MustCompile(`<meta name="description"[^>]*>`)

// withHead writes a page's head and noscript block into index.html.
func withHead(page string, h seoHead) string {
	e := html.EscapeString
	meta := `<meta name="description" content="` + e(h.Description) + `" />` +
		`<link rel="canonical" href="` + e(h.Canonical) + `" />` +
		`<meta property="og:site_name" content="AnnexMart" /><meta property="og:type" content="` + e(h.Kind) + `" />` +
		`<meta property="og:title" content="` + e(h.Title) + `" /><meta property="og:description" content="` + e(h.Description) + `" />` +
		`<meta property="og:url" content="` + e(h.Canonical) + `" /><meta property="og:image" content="` + e(h.Image) + `" />` +
		`<meta name="twitter:card" content="summary" />`
	if h.NoIndex {
		meta += `<meta name="robots" content="noindex" />`
	}
	if h.LD != nil {
		if raw, err := json.Marshal(h.LD); err == nil {
			// </script> cannot end the block early: json.Marshal writes < as <.
			meta += `<script type="application/ld+json">` + string(raw) + `</script>`
		}
	}
	page = descriptionTag.ReplaceAllString(page, "")
	page = titleTag.ReplaceAllLiteralString(page, "<title>"+e(h.Title)+"</title>"+meta)
	return strings.Replace(page, `<div id="app"></div>`, `<div id="app"></div><noscript>`+h.Body+`</noscript>`, 1)
}

// martRoutes: the public AnnexMart API.
func (a *App) martRoutes(open *gin.RouterGroup) {
	mart := open.Group("/mart")
	mart.GET("", a.martHome)
	mart.GET("/search", a.rateLimit("mart-search", 60, time.Minute), a.martSearch)
	mart.GET("/tags/:tag", a.martTag)
	mart.GET("/media/:id/:n", a.martMedia)
	mart.GET("/u/:slug", a.martProfile)
	mart.GET("/u/:slug/products", a.martProducts)
	mart.GET("/u/:slug/images/:id", a.martImage)
	mart.GET("/feed", a.martFeed)
	mart.GET("/p/:id", a.martPost)
}
