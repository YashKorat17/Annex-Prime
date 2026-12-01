package app

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"mime/multipart"
	"net/http"
	"os"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"annexprime/backend/internal/algorithms"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Profiles: every business has one, as on Instagram. It posts photos (up to ten at once, as a carousel), reels
// (short videos) and stories (a photo or video that shows for 24 hours), each with a caption and hashtags.
//
// Who sees them: every business on AnnexOne, unless the profile is private; then its network on AnnexOne (its
// customers who are AnnexOne businesses, named by their username or by a GSTIN the business confirmed, aes.go, and
// the businesses that have it as their customer) and the businesses it follows (follows.go). Stories show on the
// overview (a row of rings) from the network and the businesses followed, and on the customer list, by each
// customer who is in the network; a profile opens from either. Reels are ranked for each viewer (reelFeed).
//
// Videos have no length limit and go up in parts (uploads.go), up to maxVideoBytes; a story video longer than
// storyPart is split into parts of storyPart, as Instagram does, each its own story playing its part of the one file.
//
// Posting takes write access to posts (owners, admins and managers); anyone of the company reads. A new post
// reaches the network's open pages through an event (kafka.go), as does a story seen, which its owner counts, and a
// reel watched, which ranks it and teaches the viewer's taste.

const (
	storyLife     = 24 * time.Hour
	maxVideoBytes = 2 << 30  // 2 GB a video, sent in parts
	maxPhotoBytes = 20 << 20 // a photo, before the app shrinks it
	maxPostImages = 10
	maxStoryFiles = 10  // photos and videos added to a story at once
	maxStoryParts = 100 // stories one upload may become, a long video's parts among them
	storyPart     = 60.0
	maxCaption    = 2200 // Instagram's own limit
	maxTags       = 30
	pageOfPosts   = 24
)

var postKinds = []string{"image", "reel", "story"}

// Post is one photo post, reel or story. Media are its files, in order; a story or reel has one.
type Post struct {
	ID       string      `bson:"_id" json:"id"`
	TenantID string      `bson:"tid" json:"tid"`
	By       string      `bson:"uid" json:"-"`
	ByName   string      `bson:"by_n,omitempty" json:"byName,omitempty"`
	Kind     string      `bson:"kind" json:"kind"`
	Media    []PostMedia `bson:"media" json:"media"`
	Caption  string      `bson:"cap,omitempty" json:"caption"`
	Tags     []string    `bson:"tags,omitempty" json:"tags"`
	At       time.Time   `bson:"at" json:"at"`
	Expires  *time.Time  `bson:"exp,omitempty" json:"expiresAt,omitempty"` // stories: 24 hours after they were posted
	Edited   *time.Time  `bson:"ed_at,omitempty" json:"editedAt,omitempty"`
	// Views: how many people of other businesses opened it, counted by the story.seen event; its owner alone sees it.
	Views int `bson:"views,omitempty" json:"views,omitempty"`
	// Likes: how many businesses like it (post_likes, annexmart.go); Liked is the reader's own, never stored.
	Likes int  `bson:"likes,omitempty" json:"likes,omitempty"`
	Liked bool `bson:"-" json:"liked,omitempty"`
	// A story that is a part of a longer video: the seconds of the file it plays, its place among the parts of one
	// upload (Group), counted from 1.
	Clip  *PostClip `bson:"clip,omitempty" json:"clip,omitempty"`
	Group string    `bson:"grp,omitempty" json:"group,omitempty"`
	Part  int       `bson:"part,omitempty" json:"part,omitempty"`
	Parts int       `bson:"parts,omitempty" json:"parts,omitempty"`
	// Reels' ranking (algorithms.Score): the heat of views, watch time and shares, views watched whole, seconds
	// watched in all, and shares. Never sent.
	Hot     float64 `bson:"hot,omitempty" json:"-"`
	Whole   int     `bson:"whole,omitempty" json:"-"`
	Watched float64 `bson:"watch_s,omitempty" json:"-"`
	Shares  int     `bson:"shares,omitempty" json:"-"`
	// Filled for the reader, never stored.
	Mine     bool   `bson:"-" json:"mine,omitempty"`
	Seen     bool   `bson:"-" json:"seen,omitempty"`
	Company  string `bson:"-" json:"company,omitempty"`
	Verified bool   `bson:"-" json:"verified,omitempty"`
	Slug     string `bson:"-" json:"slug,omitempty"`
	Logo     string `bson:"-" json:"logo,omitempty"`
	City     string `bson:"-" json:"city,omitempty"`
	// Reels: how the reader stands with its business.
	Following bool `bson:"-" json:"following,omitempty"`
	FollowsMe bool `bson:"-" json:"followsYou,omitempty"`
}

// PostClip is the part of a video a story plays, in seconds.
type PostClip struct {
	From float64 `bson:"from" json:"from"`
	To   float64 `bson:"to" json:"to"`
}

// PostMedia is one file of a post: an image (JPEG, PNG or WebP) or a video (MP4, MOV or WebM), and a small copy
// (a video's cover, a photo's thumbnail) when the app sent one.
type PostMedia struct {
	Type      string  `bson:"type" json:"type"`
	Path      string  `bson:"path" json:"-"`
	Size      int64   `bson:"size" json:"size"`
	Length    float64 `bson:"len,omitempty" json:"length,omitempty"` // a video's seconds, as the app read them
	Thumb     string  `bson:"thumb,omitempty" json:"-"`
	ThumbType string  `bson:"thumb_t,omitempty" json:"-"`
	HasThumb  bool    `bson:"-" json:"thumb"`
	Video     bool    `bson:"-" json:"video"`
}

func isVideo(kind string) bool { return strings.HasPrefix(kind, "video/") }

// shown is the post as reader sees it: whose it is, and its view count only for its owner.
func (p Post) shown(reader string) Post {
	p.Mine = p.TenantID == reader
	if !p.Mine {
		p.Views = 0
	}
	for i := range p.Media {
		p.Media[i].HasThumb, p.Media[i].Video = p.Media[i].Thumb != "", isVideo(p.Media[i].Type)
	}
	if p.Tags == nil {
		p.Tags = []string{}
	}
	return p
}

// Hashtags: letters (with their marks, so हिन्दी and ગુજરાતી tags read whole), digits and underscores.
var (
	hashtagIn = regexp.MustCompile(`#([\p{L}\p{M}\p{N}_]+)`)
	tagWord   = regexp.MustCompile(`^[\p{L}\p{M}\p{N}_]{1,50}$`)
)

// postTags are the hashtags of a caption and of the tags typed beside it, lower case, each once, at most maxTags.
func postTags(caption, extra string) []string {
	out := []string{}
	add := func(t string) {
		t = strings.ToLower(strings.TrimSpace(t))
		if tagWord.MatchString(t) && !slices.Contains(out, t) && len(out) < maxTags {
			out = append(out, t)
		}
	}
	for _, m := range hashtagIn.FindAllStringSubmatch(caption, -1) {
		add(m[1])
	}
	for _, t := range strings.FieldsFunc(extra, func(r rune) bool { return r == ',' || r == '#' || unicode.IsSpace(r) }) {
		add(t)
	}
	return out
}

// postNetwork is what network finds for a company: the companies in its network, sorted, and which of its own
// customers is which of them (customer record ID → company).
type postNetwork struct {
	Companies []string          `json:"companies"`
	Parties   map[string]string `json:"parties"`
}

func (n postNetwork) has(tid string) bool {
	_, found := slices.BinarySearch(n.Companies, tid)
	return found
}

func (a *App) networkKey(tid string) string {
	return "annexprime:" + a.cfg.Database + ":network:" + tid
}

// network is a company's network on AnnexOne (see the top of this file), kept in Redis for two minutes: a customer
// added or changed reaches it by then.
func (a *App) network(ctx context.Context, tid string) (postNetwork, error) {
	if raw, err := a.redis.Get(ctx, a.networkKey(tid)).Bytes(); err == nil {
		var n postNetwork
		if json.Unmarshal(raw, &n) == nil && n.Parties != nil {
			return n, nil
		}
	}
	n := postNetwork{Companies: []string{}, Parties: map[string]string{}}
	found := map[string]bool{}
	// Its customers on AnnexOne, as an invoice to them would reach them (aesTarget): by username, or by a GSTIN the
	// business confirmed belongs to that company.
	var parties []Record
	cur, err := a.col("customers").Find(ctx, bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, "$or": bson.A{bson.M{"uname": bson.M{"$gt": ""}}, bson.M{"aes_ok": bson.M{"$gt": ""}}}},
		options.Find().SetProjection(bson.M{"uname": 1, "gstin": 1, "aes_ok": 1}).SetLimit(5000))
	if err == nil {
		err = cur.All(ctx, &parties)
	}
	if err != nil {
		return n, err
	}
	names, confirmed := []string{}, []string{}
	for _, p := range parties {
		if p.Username != "" {
			names = append(names, p.Username)
		}
		if p.AESOk != "" && p.GSTIN != "" {
			confirmed = append(confirmed, p.AESOk)
		}
	}
	byName := map[string]string{}
	if len(names) > 0 {
		var users []User
		if cur, err = a.db.Collection("users").Find(ctx, bson.M{"uname": bson.M{"$in": names}, "active": true}, options.Find().SetProjection(bson.M{"uname": 1, "tid": 1})); err == nil {
			err = cur.All(ctx, &users)
		}
		if err != nil {
			return n, err
		}
		for _, u := range users {
			byName[u.Username] = u.TenantID
		}
	}
	gstinOf := map[string]string{}
	if len(confirmed) > 0 {
		var companies []Company
		if cur, err = a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": confirmed}}, options.Find().SetProjection(bson.M{"gstin": 1})); err == nil {
			err = cur.All(ctx, &companies)
		}
		if err != nil {
			return n, err
		}
		for _, c := range companies {
			gstinOf[c.ID] = c.GSTIN
		}
	}
	for _, p := range parties {
		to := byName[p.Username]
		if to == "" && p.AESOk != "" && p.GSTIN != "" && gstinOf[p.AESOk] == p.GSTIN {
			to = p.AESOk
		}
		if to != "" && to != tid {
			n.Parties[p.ID], found[to] = to, true
		}
	}
	// The businesses that have it as their customer: by the username of one of its people, or its GSTIN confirmed.
	var people []User
	if cur, err = a.db.Collection("users").Find(ctx, bson.M{"tid": tid, "uname": bson.M{"$gt": ""}, "active": true}, options.Find().SetProjection(bson.M{"uname": 1})); err == nil {
		err = cur.All(ctx, &people)
	}
	if err != nil {
		return n, err
	}
	var self Company
	if err = a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}, options.FindOne().SetProjection(bson.M{"gstin": 1})).Decode(&self); err != nil && !errors.Is(err, docdb.ErrNoDocuments) {
		return n, err
	}
	either := bson.A{}
	if len(people) > 0 {
		mine := []string{}
		for _, u := range people {
			mine = append(mine, u.Username)
		}
		either = append(either, bson.M{"uname": bson.M{"$in": mine}})
	}
	if self.GSTIN != "" {
		either = append(either, bson.M{"gstin": self.GSTIN, "aes_ok": tid})
	}
	if len(either) > 0 {
		var sellers []string
		if err = a.col("customers").Distinct(ctx, "tid", bson.M{"$or": either, "is_delete": bson.M{"$ne": true}}).Decode(&sellers); err != nil {
			return n, err
		}
		for _, s := range sellers {
			if s != tid && s != "" {
				found[s] = true
			}
		}
	}
	for id := range found {
		n.Companies = append(n.Companies, id)
	}
	slices.Sort(n.Companies)
	if raw, e := json.Marshal(n); e == nil {
		_ = a.redis.Set(ctx, a.networkKey(tid), raw, 2*time.Minute).Err()
	}
	return n, nil
}

// companyCard is what a ring or a profile shows of a business: its handle (Slug, the company ID, the AnnexMart
// address /m/<slug>) and its verified badge (annexmart.go).
type companyCard struct {
	ID       string `bson:"_id" json:"id"`
	Name     string `bson:"name" json:"name"`
	Slug     string `bson:"slug,omitempty" json:"slug,omitempty"`
	Logo     string `bson:"logo_img,omitempty" json:"logo,omitempty"`
	City     string `bson:"city,omitempty" json:"city,omitempty"`
	State    string `bson:"state,omitempty" json:"state,omitempty"`
	Verified bool   `bson:"verified,omitempty" json:"verified,omitempty"`
	Owner    string `bson:"own,omitempty" json:"-"`
}

func (a *App) companyCards(ctx context.Context, ids []string) (map[string]companyCard, error) {
	out := map[string]companyCard{}
	if len(ids) == 0 {
		return out, nil
	}
	var cards []companyCard
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": ids}}, options.Find().SetProjection(bson.M{"name": 1, "slug": 1, "logo_img": 1, "city": 1, "state": 1, "verified": 1, "own": 1}))
	if err == nil {
		err = cur.All(ctx, &cards)
	}
	roots := a.rootTenants(ctx)
	for _, c := range cards {
		c.Verified = c.Verified || roots[c.ID] || (c.Owner != "" && roots["user:"+c.Owner])
		out[c.ID] = c
	}
	return out, err
}

// seenBy is which of these posts the person opened.
func (a *App) seenBy(ctx context.Context, uid string, ids []string) (map[string]bool, error) {
	out := map[string]bool{}
	if len(ids) == 0 {
		return out, nil
	}
	var views []struct {
		Post string `bson:"pid"`
	}
	cur, err := a.mart.Collection("post_views").Find(ctx, bson.M{"vu": uid, "pid": bson.M{"$in": ids}}, options.Find().SetProjection(bson.M{"pid": 1}))
	if err == nil {
		err = cur.All(ctx, &views)
	}
	for _, v := range views {
		out[v.Post] = true
	}
	return out, err
}

func (a *App) findPosts(ctx context.Context, filter bson.M, opts ...options.Lister[options.FindOptions]) ([]Post, error) {
	posts := []Post{}
	cur, err := a.mart.Collection("posts").Find(ctx, filter, opts...)
	if err == nil {
		err = cur.All(ctx, &posts)
	}
	return posts, err
}

// storyRing is one business's live stories, oldest first, as the overview's row shows them.
type storyRing struct {
	companyCard
	Mine    bool      `json:"mine"`
	Seen    bool      `json:"seen"` // every story of it opened already
	Latest  time.Time `json:"latest"`
	Stories []Post    `json:"stories"`
}

// storyRings: the overview's row. The company's own ring comes first (empty when it has no story), then those of its
// network and the businesses it follows, the ones with stories not yet opened first, latest first. parties says which
// customer is which company, so the customer list rings the customers whose stories are live.
func (a *App) storyRings(c *gin.Context) {
	ctx, me, uid := c.Request.Context(), tenant(c), actor(c).ID
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	n := x.network
	stories, err := a.findPosts(ctx, bson.M{"tid": bson.M{"$in": append([]string{me}, x.close()...)}, "kind": "story", "exp": bson.M{"$gt": time.Now().UTC()}},
		options.Find().SetSort(bson.D{{Key: "at", Value: 1}, {Key: "part", Value: 1}}).SetLimit(3000))
	if err != nil {
		dbError(c, err)
		return
	}
	ids, owners := []string{}, []string{me}
	for _, s := range stories {
		ids = append(ids, s.ID)
		if !slices.Contains(owners, s.TenantID) {
			owners = append(owners, s.TenantID)
		}
	}
	seen, err := a.seenBy(ctx, uid, ids)
	if err != nil {
		dbError(c, err)
		return
	}
	cards, err := a.companyCards(ctx, owners)
	if err != nil {
		dbError(c, err)
		return
	}
	rings := map[string]*storyRing{}
	for _, id := range owners {
		rings[id] = &storyRing{companyCard: cmp.Or(cards[id], companyCard{ID: id, Name: "A business"}), Mine: id == me, Seen: true, Stories: []Post{}}
	}
	for _, s := range stories {
		r := rings[s.TenantID]
		s = s.shown(me)
		s.Seen = s.Mine || seen[s.ID]
		r.Stories = append(r.Stories, s)
		r.Seen = r.Seen && s.Seen
		r.Latest = s.At
	}
	out := []storyRing{*rings[me]}
	others := []storyRing{}
	for id, r := range rings {
		if id != me && len(r.Stories) > 0 {
			others = append(others, *r)
		}
	}
	slices.SortFunc(others, func(x, y storyRing) int {
		if x.Seen != y.Seen {
			if x.Seen {
				return 1
			}
			return -1
		}
		return y.Latest.Compare(x.Latest)
	})
	ok(c, 200, "Stories", gin.H{"rings": append(out, others...), "parties": n.Parties})
}

// tagCount is one hashtag of a business and how many of its posts carry it.
type tagCount struct {
	Tag string `bson:"tag" json:"tag"`
	N   int    `bson:"n" json:"n"`
}

// postProfile is a business's profile: who it is, its counts, live stories, top hashtags and a page of its posts
// and reels, newest first (?kind=image|reel, ?tag=, ?before=<the last one's time>). :tid is "me" for one's own.
func (a *App) postProfile(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	tid := c.Param("tid")
	if tid == "me" {
		tid = me
	}
	if _, err := uuid.Parse(tid); err != nil {
		fail(c, 404, "Profile not found")
		return
	}
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	cards, err := a.companyCards(ctx, []string{tid})
	if err != nil {
		dbError(c, err)
		return
	}
	card, found := cards[tid]
	if !found {
		fail(c, 404, "Profile not found")
		return
	}
	settings, err := a.profileSettings(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	followers, following, err := a.followCounts(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	head := gin.H{"company": card, "mine": tid == me, "canPost": tid == me && canWrite(actor(c).Role, "posts"), "canFollow": canWrite(actor(c).Role, "posts"),
		"private": settings.Private, "bio": settings.Bio, "link": settings.Link, "followers": followers, "following": following, "relation": x.relation(tid),
		"blocked": has(x.blocking, tid)}
	if has(x.blockedBy, tid) {
		fail(c, 404, "Profile not found")
		return
	}
	// A private profile the reader may not see shows who it is and its counts, as Instagram does: following it asks
	// for a follow back, which opens it.
	if !x.sees(tid) {
		head["locked"] = true
		for _, k := range []string{"image", "reel"} {
			n, e := a.mart.Collection("posts").CountDocuments(ctx, bson.M{"tid": tid, "kind": k})
			if e != nil {
				dbError(c, e)
				return
			}
			head[map[string]string{"image": "posts", "reel": "reels"}[k]] = n
		}
		head["stories"], head["items"], head["tags"], head["next"] = []Post{}, []Post{}, []tagCount{}, ""
		ok(c, 200, card.Name, head)
		return
	}
	filter := bson.M{"tid": tid, "kind": bson.M{"$in": []string{"image", "reel"}}}
	if k := c.Query("kind"); k == "image" || k == "reel" {
		filter["kind"] = k
	}
	if t := strings.ToLower(strings.TrimPrefix(c.Query("tag"), "#")); t != "" {
		if !tagWord.MatchString(t) {
			fail(c, 400, "A hashtag is letters, digits and underscores")
			return
		}
		filter["tags"] = t
	}
	if before, e := time.Parse(time.RFC3339Nano, c.Query("before")); e == nil {
		filter["at"] = bson.M{"$lt": before}
	}
	items, err := a.findPosts(ctx, filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetLimit(pageOfPosts+1))
	if err != nil {
		dbError(c, err)
		return
	}
	next := ""
	if len(items) > pageOfPosts {
		items = items[:pageOfPosts]
		next = items[len(items)-1].At.Format(time.RFC3339Nano)
	}
	for i := range items {
		items[i] = items[i].shown(me)
	}
	if err = a.markLiked(ctx, me, items); err != nil {
		dbError(c, err)
		return
	}
	stories, err := a.findPosts(ctx, bson.M{"tid": tid, "kind": "story", "exp": bson.M{"$gt": time.Now().UTC()}}, options.Find().SetSort(bson.D{{Key: "at", Value: 1}, {Key: "part", Value: 1}}))
	if err != nil {
		dbError(c, err)
		return
	}
	ids := []string{}
	for _, s := range stories {
		ids = append(ids, s.ID)
	}
	seen, err := a.seenBy(ctx, actor(c).ID, ids)
	if err != nil {
		dbError(c, err)
		return
	}
	for i := range stories {
		stories[i] = stories[i].shown(me)
		stories[i].Seen = stories[i].Mine || seen[stories[i].ID]
	}
	counts := map[string]int64{}
	for _, k := range []string{"image", "reel"} {
		if counts[k], err = a.mart.Collection("posts").CountDocuments(ctx, bson.M{"tid": tid, "kind": k}); err != nil {
			dbError(c, err)
			return
		}
	}
	tags := []tagCount{}
	cur, err := a.mart.Collection("post_tags").Find(ctx, bson.M{"tid": tid}, options.Find().SetSort(bson.D{{Key: "n", Value: -1}, {Key: "tag", Value: 1}}).SetLimit(15))
	if err == nil {
		err = cur.All(ctx, &tags)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	shown, err := a.col("products").CountDocuments(ctx, bson.M{"tid": tid, "on_prof": true, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		dbError(c, err)
		return
	}
	head["posts"], head["reels"], head["stories"], head["items"], head["next"], head["tags"], head["products"] = counts["image"], counts["reel"], stories, items, next, tags, shown
	ok(c, 200, card.Name, head)
}

// tagPosts: the posts and reels with a hashtag that the company may see (its own, its network's, the businesses it
// follows and every public profile's), newest first.
func (a *App) tagPosts(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	tag := strings.ToLower(strings.TrimPrefix(c.Param("tag"), "#"))
	if !tagWord.MatchString(tag) {
		fail(c, 400, "A hashtag is letters, digits and underscores")
		return
	}
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	filter := bson.M{"tags": tag, "kind": bson.M{"$in": []string{"image", "reel"}}, "$or": x.visibleFilter()["$or"]}
	if before, e := time.Parse(time.RFC3339Nano, c.Query("before")); e == nil {
		filter["at"] = bson.M{"$lt": before}
	}
	items, err := a.findPosts(ctx, filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetLimit(pageOfPosts+1))
	if err != nil {
		dbError(c, err)
		return
	}
	next := ""
	if len(items) > pageOfPosts {
		items = items[:pageOfPosts]
		next = items[len(items)-1].At.Format(time.RFC3339Nano)
	}
	owners := []string{}
	for _, p := range items {
		if !slices.Contains(owners, p.TenantID) {
			owners = append(owners, p.TenantID)
		}
	}
	cards, err := a.companyCards(ctx, owners)
	if err != nil {
		dbError(c, err)
		return
	}
	for i := range items {
		items[i] = items[i].shown(me)
		items[i].Company, items[i].Logo, items[i].Verified = cards[items[i].TenantID].Name, cards[items[i].TenantID].Logo, cards[items[i].TenantID].Verified
	}
	_ = a.markLiked(ctx, me, items)
	ok(c, 200, "#"+tag, gin.H{"tag": tag, "items": items, "next": next})
}

// sniffMedia names an upload's type by its first bytes: an image of imageExt, or a video. HEIC and AVIF photos
// share the MP4 box format, so their brands are not videos.
func sniffMedia(head []byte) (kind, ext string) {
	if image := http.DetectContentType(head); imageExt[image] != "" {
		return image, imageExt[image]
	}
	if len(head) >= 12 && string(head[4:8]) == "ftyp" {
		switch brand := string(head[8:12]); brand {
		case "heic", "heix", "hevc", "mif1", "msf1", "avif", "avis":
			return "", ""
		case "qt  ":
			return "video/quicktime", ".mov"
		default:
			return "video/mp4", ".mp4"
		}
	}
	if len(head) >= 4 && head[0] == 0x1A && head[1] == 0x45 && head[2] == 0xDF && head[3] == 0xA3 {
		return "video/webm", ".webm"
	}
	return "", ""
}

// storeMedia checks one uploaded file and writes it under the company's posts folder; problem says what is wrong.
func (a *App) storeMedia(header *multipart.FileHeader, rel func(ext string) string, videoOK, imageOK bool) (m PostMedia, problem string, err error) {
	if header.Size < 1 {
		return m, "A file is empty", nil
	}
	src, err := header.Open()
	if err != nil {
		return m, "", err
	}
	defer src.Close()
	head := make([]byte, 512)
	n, _ := io.ReadFull(src, head)
	kind, ext := sniffMedia(head[:n])
	if problem = mediaProblem(kind, header.Size, videoOK, imageOK); problem != "" {
		return m, problem, nil
	}
	m.Type, m.Size, m.Path = kind, header.Size, rel(ext)
	if _, err = src.Seek(0, io.SeekStart); err != nil {
		return m, "", err
	}
	return m, "", writeFile(a.uploadPath(m.Path), io.LimitReader(src, header.Size))
}

// createPost publishes a post, reel or story from a form: kind, caption, tags (typed beside the caption), the files in
// order (upload: the IDs of uploads in parts, uploads.go; or file: the files themselves, for small ones), seconds (each
// video's length as the app read it, in the same order) and thumb (each file's small copy or a video's cover; optional).
// A post takes up to ten photos; a reel one video of any length; a story up to ten photos and videos, each its own
// story, and a video longer than a minute split into one-minute parts.
func (a *App) createPost(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	kind := c.PostForm("kind")
	if !slices.Contains(postKinds, kind) {
		fail(c, 400, "Post a photo, a reel or a story")
		return
	}
	form, err := c.MultipartForm()
	if err != nil {
		fail(c, 400, "Send the post as a form with its files")
		return
	}
	files, uploads, thumbs, seconds := form.File["file"], form.Value["upload"], form.File["thumb"], form.Value["seconds"]
	count := len(files) + len(uploads)
	most := map[string]int{"image": maxPostImages, "reel": 1, "story": maxStoryFiles}[kind]
	if count == 0 || count > most || (len(files) > 0 && len(uploads) > 0) {
		fail(c, 400, map[string]string{"image": "Add 1 to 10 photos", "reel": "Add one video", "story": "Add 1 to 10 photos or videos"}[kind])
		return
	}
	caption := strings.TrimSpace(c.PostForm("caption"))
	if utf8.RuneCountInString(caption) > maxCaption {
		fail(c, 400, "A caption is at most 2,200 characters")
		return
	}
	u, now := actor(c), time.Now().UTC().Truncate(time.Millisecond)
	tags := postTags(caption, c.PostForm("tags"))
	p := Post{ID: uuid.NewString(), TenantID: tenant(c), By: u.ID, ByName: u.Name, Kind: kind, Caption: caption, Tags: tags, At: now, Media: []PostMedia{}}
	removeFiles := func(media []PostMedia) {
		for _, m := range media {
			_ = os.Remove(a.uploadPath(m.Path))
			if m.Thumb != "" {
				_ = os.Remove(a.uploadPath(m.Thumb))
			}
		}
	}
	for i := range count {
		name := fmt.Sprintf("%s-%d", p.ID, i)
		rel := func(ext string) string { return uploadRel(p.TenantID, "posts", name, ext, now) }
		var m PostMedia
		var problem string
		if len(uploads) > 0 {
			m, problem, err = a.takeUpload(c, uploads[i], rel, kind != "image", kind != "reel")
		} else {
			m, problem, err = a.storeMedia(files[i], rel, kind != "image", kind != "reel")
		}
		if problem != "" || err != nil {
			removeFiles(p.Media)
			for _, id := range uploads[min(i+1, len(uploads)):] {
				var rest PostUpload
				if a.files.Collection("post_uploads").FindOne(c.Request.Context(), bson.M{"_id": id, "tid": p.TenantID}).Decode(&rest) == nil {
					a.dropUpload(c.Request.Context(), rest)
				}
			}
			if problem != "" {
				fail(c, 400, problem)
			} else {
				log.Printf("request %s storing a post's file failed: %v", c.Writer.Header().Get("X-Request-ID"), err)
				fail(c, 500, "The post could not be stored")
			}
			return
		}
		if i < len(seconds) && isVideo(m.Type) {
			if s, e := strconv.ParseFloat(seconds[i], 64); e == nil && s > 0 && s < 24*3600 {
				m.Length = s
			}
		}
		p.Media = append(p.Media, m)
		if i < len(thumbs) && thumbs[i].Size <= maxThumbBytes {
			small, problem, err := a.storeMedia(thumbs[i], func(ext string) string { return uploadRel(p.TenantID, "posts", name+".thumb", ext, now) }, false, true)
			if err == nil && problem == "" {
				p.Media[i].Thumb, p.Media[i].ThumbType = small.Path, small.Type
			}
		}
	}
	// A story is one post a file, a long video's parts each their own, in order a millisecond apart.
	posts := []Post{p}
	if kind == "story" {
		posts = []Post{}
		end := now.Add(storyLife)
		for _, m := range p.Media {
			parts := [][2]float64{{0, 0}}
			if isVideo(m.Type) && m.Length > storyPart+0.5 {
				parts = algorithms.StoryParts(m.Length, storyPart, maxStoryParts)
			}
			for j, part := range parts {
				if len(posts) >= maxStoryParts {
					break
				}
				s := Post{ID: uuid.NewString(), TenantID: p.TenantID, By: u.ID, ByName: u.Name, Kind: kind, Caption: caption, Tags: tags, Media: []PostMedia{m},
					At: now.Add(time.Duration(len(posts)) * time.Millisecond), Expires: &end, Group: p.ID}
				if len(parts) > 1 {
					s.Clip, s.Part, s.Parts = &PostClip{From: part[0], To: part[1]}, j+1, len(parts)
				}
				posts = append(posts, s)
			}
		}
	}
	what := map[string]string{"image": "post", "reel": "reel", "story": "story"}[kind]
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		docs := []any{}
		for _, x := range posts {
			docs = append(docs, x)
		}
		if _, e := a.mart.Collection("posts").InsertMany(ctx, docs); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "published "+what, "posts", p.ID, fmt.Sprintf("%s · %d file(s)%s", what, len(p.Media), tagLine(p.Tags)), nil, posts[0])
	})
	if err != nil {
		removeFiles(p.Media)
		dbError(c, err)
		return
	}
	a.emit(topicPosts, Event{Type: "post.published", TID: p.TenantID, UID: u.ID, ID: posts[0].ID, Kind: kind, Tags: p.Tags})
	message := map[string]string{"image": "Posted", "reel": "Reel posted", "story": "Added to your story for 24 hours"}[kind]
	if len(posts) > 1 {
		message = fmt.Sprintf("Added to your story as %d parts for 24 hours", len(posts))
	}
	ok(c, 201, message, posts[0].shown(p.TenantID))
}

func tagLine(tags []string) string {
	if len(tags) == 0 {
		return ""
	}
	return " · #" + strings.Join(tags, " #")
}

// ownPost reads a post of the signed-in company, for its changes; another company's is not found.
func (a *App) ownPost(c *gin.Context) (Post, bool) {
	var p Post
	if err := a.mart.Collection("posts").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&p); err != nil {
		if errors.Is(err, docdb.ErrNoDocuments) {
			fail(c, 404, "Post not found")
		} else {
			dbError(c, err)
		}
		return p, false
	}
	return p, true
}

// editPost changes a post's caption and hashtags.
func (a *App) editPost(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	var in struct {
		Caption string `json:"caption"`
		Tags    string `json:"tags"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid caption", err)
		return
	}
	in.Caption = strings.TrimSpace(in.Caption)
	if utf8.RuneCountInString(in.Caption) > maxCaption {
		fail(c, 400, "A caption is at most 2,200 characters")
		return
	}
	p, found := a.ownPost(c)
	if !found {
		return
	}
	before := p
	now := time.Now().UTC().Truncate(time.Millisecond)
	p.Caption, p.Tags, p.Edited = in.Caption, postTags(in.Caption, in.Tags), &now
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.mart.Collection("posts").UpdateOne(ctx, bson.M{"_id": p.ID, "tid": p.TenantID}, bson.M{"$set": bson.M{"cap": p.Caption, "tags": p.Tags, "ed_at": now}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "edited post", "posts", p.ID, "Caption"+tagLine(p.Tags), gin.H{"caption": before.Caption, "tags": before.Tags}, gin.H{"caption": p.Caption, "tags": p.Tags})
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.emit(topicPosts, Event{Type: "post.published", TID: p.TenantID, UID: actor(c).ID, ID: p.ID, Kind: p.Kind, Tags: p.Tags})
	ok(c, 200, "Caption saved", p.shown(p.TenantID))
}

// removePost deletes a post with its files and views.
func (a *App) removePost(ctx context.Context, p Post) error {
	if _, err := a.mart.Collection("posts").DeleteOne(ctx, bson.M{"_id": p.ID, "tid": p.TenantID}); err != nil {
		return err
	}
	if _, err := a.mart.Collection("post_views").DeleteMany(ctx, bson.M{"tid": p.TenantID, "pid": p.ID}); err != nil {
		return err
	}
	if _, err := a.mart.Collection("post_likes").DeleteMany(ctx, bson.M{"pid": p.ID}); err != nil {
		return err
	}
	for _, m := range p.Media {
		// A long story video's parts share its file: the last part removed takes it.
		if n, err := a.mart.Collection("posts").CountDocuments(ctx, bson.M{"tid": p.TenantID, "media.path": m.Path}); err != nil || n > 0 {
			if err != nil {
				return err
			}
			continue
		}
		for _, f := range []string{m.Path, m.Thumb} {
			if f != "" && validUpload(p.TenantID, f) {
				if err := os.Remove(a.uploadPath(f)); err != nil && !errors.Is(err, os.ErrNotExist) {
					log.Printf("posts: removing %s failed: %v", f, err)
				}
			}
		}
	}
	return nil
}

func (a *App) deletePost(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	p, found := a.ownPost(c)
	if !found {
		return
	}
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.removePost(ctx, p); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted "+map[string]string{"image": "post", "reel": "reel", "story": "story"}[p.Kind], "posts", p.ID, p.Kind+tagLine(p.Tags), p, nil)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.emit(topicPosts, Event{Type: "post.deleted", TID: p.TenantID, UID: actor(c).ID, ID: p.ID, Kind: p.Kind})
	ok(c, 200, "Deleted", nil)
}

// visiblePost reads a post the signed-in company may see; any other is not found.
func (a *App) visiblePost(c *gin.Context) (Post, bool) {
	var p Post
	ctx := c.Request.Context()
	err := a.mart.Collection("posts").FindOne(ctx, bson.M{"_id": c.Param("id")}).Decode(&p)
	if err == nil {
		var see bool
		if see, err = a.canSee(ctx, tenant(c), p.TenantID); err == nil && !see {
			err = docdb.ErrNoDocuments
		}
	}
	// A story past its 24 hours is gone for everyone, though the hourly clean-up may not have removed it yet.
	if err == nil && p.Expires != nil && time.Now().After(*p.Expires) {
		err = docdb.ErrNoDocuments
	}
	if err != nil {
		if errors.Is(err, docdb.ErrNoDocuments) {
			fail(c, 404, "Post not found")
		} else {
			dbError(c, err)
		}
		return p, false
	}
	return p, true
}

// postMedia streams one file of a post (?size=thumb: its small copy, when it has one), with ranges, so a video
// starts playing before it has all arrived.
func (a *App) postMedia(c *gin.Context) {
	p, found := a.visiblePost(c)
	if !found {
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
	c.Header("Cache-Control", "private, max-age=86400")
	http.ServeContent(c.Writer, c.Request, "", p.At, f)
}

// seePost counts a post or story as opened by this person (once each), unless it is their own company's.
func (a *App) seePost(c *gin.Context) {
	p, found := a.visiblePost(c)
	if !found {
		return
	}
	if p.TenantID != tenant(c) {
		a.emit(topicPosts, Event{Type: "story.seen", TID: p.TenantID, ID: p.ID, Kind: p.Kind, ViewerTID: tenant(c), ViewerUID: actor(c).ID})
	}
	c.Status(204)
}

// postViews lists who of other businesses opened one of the company's posts, latest first.
func (a *App) postViews(c *gin.Context) {
	p, found := a.ownPost(c)
	if !found {
		return
	}
	ctx := c.Request.Context()
	var views []struct {
		TID string    `bson:"vt"`
		UID string    `bson:"vu"`
		At  time.Time `bson:"at"`
	}
	cur, err := a.mart.Collection("post_views").Find(ctx, bson.M{"tid": p.TenantID, "pid": p.ID}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(500))
	if err == nil {
		err = cur.All(ctx, &views)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	companies, people := []string{}, []string{}
	for _, v := range views {
		companies, people = append(companies, v.TID), append(people, v.UID)
	}
	cards, err := a.companyCards(ctx, companies)
	if err != nil {
		dbError(c, err)
		return
	}
	names := map[string]string{}
	if len(people) > 0 {
		var users []User
		if cur, err = a.db.Collection("users").Find(ctx, bson.M{"_id": bson.M{"$in": people}}, options.Find().SetProjection(bson.M{"name": 1})); err == nil {
			err = cur.All(ctx, &users)
		}
		if err != nil {
			dbError(c, err)
			return
		}
		for _, u := range users {
			names[u.ID] = u.Name
		}
	}
	type viewer struct {
		Name    string    `json:"name"`
		Company string    `json:"company"`
		Logo    string    `json:"logo,omitempty"`
		At      time.Time `json:"at"`
	}
	out := []viewer{}
	for _, v := range views {
		out = append(out, viewer{Name: cmp.Or(names[v.UID], "Someone"), Company: cmp.Or(cards[v.TID].Name, "A business"), Logo: cards[v.TID].Logo, At: v.At})
	}
	ok(c, 200, fmt.Sprintf("Seen by %d", len(out)), out)
}

// postChanged handles post.published and post.deleted (kafka.go): the company's hashtag counts are counted again,
// and the open pages of every business in its network hear of it, so their story rings and feeds load it.
func (a *App) postChanged(ctx context.Context, e Event) error {
	var counts []tagCount
	cur, err := a.mart.Collection("posts").Aggregate(ctx, docdb.Pipeline{
		{{Key: "$match", Value: bson.M{"tid": e.TID, "tags.0": bson.M{"$exists": true}}}},
		{{Key: "$unwind", Value: "$tags"}},
		{{Key: "$group", Value: bson.M{"_id": "$tags", "n": bson.M{"$sum": 1}}}},
		{{Key: "$sort", Value: bson.D{{Key: "n", Value: -1}, {Key: "_id", Value: 1}}}},
		{{Key: "$limit", Value: 100}},
		{{Key: "$project", Value: bson.M{"_id": 0, "tag": "$_id", "n": 1}}},
	})
	if err == nil {
		err = cur.All(ctx, &counts)
	}
	if err != nil {
		return err
	}
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e2 := a.mart.Collection("post_tags").DeleteMany(ctx, bson.M{"tid": e.TID}); e2 != nil {
			return e2
		}
		if len(counts) == 0 {
			return nil
		}
		docs := []any{}
		for _, t := range counts {
			docs = append(docs, bson.M{"_id": e.TID + "/" + t.Tag, "tid": e.TID, "tag": t.Tag, "n": t.N})
		}
		_, e2 := a.mart.Collection("post_tags").InsertMany(ctx, docs)
		return e2
	})
	if err != nil {
		return err
	}
	n, err := a.network(ctx, e.TID)
	if err != nil {
		return err
	}
	for _, tid := range append(n.Companies, e.TID) {
		a.changed(tid, "posts", "")
	}
	return nil
}

// storySeen handles story.seen: the view is kept once a person a post, and its owner's count goes up by it.
func (a *App) storySeen(ctx context.Context, e Event) error {
	res, err := a.mart.Collection("post_views").UpdateOne(ctx, bson.M{"_id": e.ID + "/" + e.ViewerUID},
		bson.M{"$setOnInsert": bson.M{"pid": e.ID, "tid": e.TID, "vt": e.ViewerTID, "vu": e.ViewerUID, "at": e.At}}, options.UpdateOne().SetUpsert(true))
	if err != nil || res.UpsertedCount == 0 {
		return err
	}
	_, err = a.mart.Collection("posts").UpdateOne(ctx, bson.M{"_id": e.ID, "tid": e.TID}, bson.M{"$inc": bson.M{"views": 1}})
	return err
}

// autoExpireStories removes stories past their 24 hours, with their files and views, every ten minutes.
func (a *App) autoExpireStories() {
	time.Sleep(time.Minute)
	for {
		safely("story clean-up", a.expireStories)
		safely("upload clean-up", a.expireUploads)
		safely("storage upload clean-up", a.expireStorageUploads)
		select {
		case <-a.quit:
			return
		case <-time.After(10 * time.Minute):
		}
	}
}

func (a *App) expireStories() {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	stories, err := a.findPosts(ctx, bson.M{"kind": "story", "exp": bson.M{"$lte": time.Now().UTC()}}, options.Find().SetLimit(1000))
	if err != nil {
		log.Printf("story clean-up: %v", err)
		return
	}
	done := map[string]bool{}
	for _, s := range stories {
		if err = a.removePost(ctx, s); err != nil {
			log.Printf("story clean-up of %s: %v", s.ID, err)
			continue
		}
		if !done[s.TenantID] {
			done[s.TenantID] = true
			a.emit(topicPosts, Event{Type: "post.deleted", TID: s.TenantID, ID: s.ID, Kind: "story"})
		}
	}
}
