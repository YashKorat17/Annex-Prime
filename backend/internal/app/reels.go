package app

import (
	"context"
	"encoding/json"
	"hash/fnv"
	"math/rand/v2"
	"slices"
	"strconv"
	"strings"
	"time"

	"annexprime/backend/internal/algorithms"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Reels, ranked for each viewer (algorithms.Score): the businesses it follows and its network first, then reels of its
// state and city, what its people love to watch (hashtags and businesses, from their watch time), what is trending on
// AnnexOne and what is watched to the end; reels it watched sink, and no business fills the screen. The ranking is
// worked out once a visit and kept in Redis, so paging through it is stable; a new visit ranks again.
//
// A reel watched sends reel.watched (kafka.go, topicReels): its heat and whole views go up, and the viewer's taste learns.

const (
	pageOfReels  = 6
	feedLife     = time.Hour
	reelCands    = 400 // the reels a ranking weighs: the latest of the close ones and the hottest of the rest
	reelDays     = 120 // how far back the rest go
	reelRunMost  = 2   // one business at most this many reels in a row
	maxWatchSecs = 6 * 3600
)

// reelTaste is a company's love zone: heat sums by hashtag and by business (algorithms.Taste).
type reelTaste struct {
	ID     string             `bson:"_id"`
	Tags   map[string]float64 `bson:"tags,omitempty"`
	Owners map[string]float64 `bson:"owners,omitempty"`
}

func (a *App) feedKey(uid, token string) string {
	return "annexprime:" + a.cfg.Database + ":reels:" + uid + ":" + token
}

// reelFeed: GET /posts/reels?cursor=<token>:<offset>&first=<reel>. Without a cursor it ranks afresh (first, a reel sent
// in a message, leads when the viewer may see it); with one it reads the next page of that ranking.
func (a *App) reelFeed(c *gin.Context) {
	ctx, me, uid := c.Request.Context(), tenant(c), actor(c).ID
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	var order []string
	token, offset := "", 0
	if cursor := c.Query("cursor"); cursor != "" {
		t, o, _ := strings.Cut(cursor, ":")
		offset, _ = strconv.Atoi(o)
		if raw, e := a.redis.Get(ctx, a.feedKey(uid, t)).Bytes(); e == nil && json.Unmarshal(raw, &order) == nil && offset >= 0 {
			token = t
		} else {
			offset = 0
		}
	}
	if token == "" {
		if order, err = a.rankReels(ctx, x, uid, c.Query("first")); err != nil {
			dbError(c, err)
			return
		}
		token = randomToken()[:16]
		if raw, e := json.Marshal(order); e == nil {
			_ = a.redis.Set(ctx, a.feedKey(uid, token), raw, feedLife).Err()
		}
	}
	end := min(len(order), offset+pageOfReels)
	ids := order[min(offset, end):end]
	items, err := a.findPosts(ctx, bson.M{"_id": bson.M{"$in": ids}, "kind": "reel"})
	if err != nil {
		dbError(c, err)
		return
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
	byID := map[string]Post{}
	for _, p := range items {
		if !x.sees(p.TenantID) {
			continue // the business went private since the ranking
		}
		p = p.shown(me)
		card := cards[p.TenantID]
		p.Company, p.Logo, p.City, p.Verified = card.Name, card.Logo, card.City, card.Verified
		r := x.relation(p.TenantID)
		p.Following, p.FollowsMe = r.Following, r.FollowsMe
		byID[p.ID] = p
	}
	out := []Post{}
	for _, id := range ids {
		if p, found := byID[id]; found {
			out = append(out, p)
		}
	}
	if err = a.markLiked(ctx, me, out); err != nil {
		dbError(c, err)
		return
	}
	next := ""
	if end < len(order) {
		next = token + ":" + strconv.Itoa(end)
	}
	ok(c, 200, "Reels", gin.H{"items": out, "next": next, "network": len(x.close())})
}

// rankReels orders the reels the viewer may see, best first.
func (a *App) rankReels(ctx context.Context, x audience, uid, first string) ([]string, error) {
	now := time.Now().UTC()
	fields := options.Find().SetProjection(bson.M{"media": 0, "cap": 0})
	close, err := a.findPosts(ctx, bson.M{"kind": "reel", "tid": bson.M{"$in": append(x.close(), x.me)}}, fields.SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(reelCands/2))
	if err != nil {
		return nil, err
	}
	rest, err := a.findPosts(ctx, bson.M{"kind": "reel", "tid": bson.M{"$nin": x.private}, "at": bson.M{"$gt": now.AddDate(0, 0, -reelDays)}},
		options.Find().SetProjection(bson.M{"media": 0, "cap": 0}).SetSort(bson.D{{Key: "hot", Value: -1}, {Key: "at", Value: -1}}).SetLimit(reelCands))
	if err != nil {
		return nil, err
	}
	all := append(close, rest...)
	if first != "" {
		if lead, e := a.findPosts(ctx, bson.M{"_id": first, "kind": "reel"}, options.Find().SetProjection(bson.M{"media": 0, "cap": 0})); e == nil {
			all = append(lead, all...)
		}
	}
	pool, ids, owners := []Post{}, []string{}, []string{}
	for _, p := range all {
		if slices.Contains(ids, p.ID) || !x.sees(p.TenantID) {
			continue
		}
		pool, ids = append(pool, p), append(ids, p.ID)
		if !slices.Contains(owners, p.TenantID) {
			owners = append(owners, p.TenantID)
		}
	}
	if len(pool) == 0 {
		return []string{}, nil
	}
	cards, err := a.companyCards(ctx, append(owners, x.me))
	if err != nil {
		return nil, err
	}
	seen, err := a.seenBy(ctx, uid, ids)
	if err != nil {
		return nil, err
	}
	var t reelTaste
	_ = a.mart.Collection("reel_taste").FindOne(ctx, bson.M{"_id": x.me}).Decode(&t)
	taste := algorithms.Taste{Tags: t.Tags, Owners: t.Owners}
	self := cards[x.me]
	// The exploration draws are seeded by the viewer and the hour, so a ranking is the same within a visit.
	h := fnv.New64a()
	_, _ = h.Write([]byte(uid + now.Format("2006010215")))
	rng := rand.New(rand.NewPCG(h.Sum64(), 0x5eed))
	ranked := []algorithms.Ranked{}
	for _, p := range pool {
		card := cards[p.TenantID]
		r := x.relation(p.TenantID)
		sig := algorithms.ReelSignals{ID: p.ID, Owner: p.TenantID, At: p.At, Hot: p.Hot, Views: float64(p.Views), Whole: float64(p.Whole), Tags: p.Tags,
			Mine: p.TenantID == x.me, Follows: r.Following, FollowsMe: r.FollowsMe, Network: r.Network, Seen: seen[p.ID],
			State: self.State != "" && strings.EqualFold(card.State, self.State), City: self.City != "" && strings.EqualFold(card.City, self.City)}
		ranked = append(ranked, algorithms.Ranked{ID: p.ID, Owner: p.TenantID, Score: algorithms.Score(sig, taste, now, rng.Float64)})
	}
	out := []string{}
	if first != "" && slices.Contains(ids, first) {
		out = append(out, first)
	}
	for _, r := range algorithms.Diversify(ranked, reelRunMost) {
		if r.ID != first {
			out = append(out, r.ID)
		}
	}
	return out, nil
}

// watchReel: POST /posts/:id/watch {seconds, whole}, how long a person watched a reel before leaving it.
func (a *App) watchReel(c *gin.Context) {
	p, found := a.visiblePost(c)
	if !found {
		return
	}
	var in struct {
		Seconds float64 `json:"seconds"`
		Whole   bool    `json:"whole"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || in.Seconds < 0 || in.Seconds > maxWatchSecs {
		fail(c, 400, "Invalid watch time")
		return
	}
	if p.Kind == "reel" && p.TenantID != tenant(c) && (in.Seconds >= 1 || in.Whole) {
		length := 0.0
		if len(p.Media) > 0 {
			length = p.Media[0].Length
		}
		a.emit(topicReels, Event{Type: "reel.watched", EventID: uuid.NewString(), TID: p.TenantID, ID: p.ID, Tags: p.Tags, ViewerTID: tenant(c), ViewerUID: actor(c).ID,
			Seconds: in.Seconds, Length: length, Whole: in.Whole})
	}
	c.Status(204)
}

// reelWatched handles reel.watched and reel.shared once each (post_watches keeps the event's ID): the reel's heat and
// whole views (one a person) go up, and the watching company's taste learns its hashtags and business.
func (a *App) reelWatched(ctx context.Context, e Event) error {
	if e.EventID == "" {
		return nil
	}
	res, err := a.mart.Collection("post_watches").UpdateOne(ctx, bson.M{"_id": e.EventID},
		bson.M{"$setOnInsert": bson.M{"pid": e.ID, "tid": e.TID, "vt": e.ViewerTID, "vu": e.ViewerUID, "s": e.Seconds, "whole": e.Whole, "at": e.At}}, options.UpdateOne().SetUpsert(true))
	if err != nil || res.UpsertedCount == 0 {
		return err
	}
	w := algorithms.WatchWeight(e.Seconds, e.Length)
	if e.Whole {
		w = algorithms.WeightView + algorithms.WeightWhole
	}
	inc := bson.M{"hot": algorithms.Heat(w, e.At), "watch_s": e.Seconds}
	if e.Type == "reel.shared" {
		w = algorithms.WeightShare
		inc = bson.M{"hot": algorithms.Heat(w, e.At), "shares": 1}
	}
	if e.Whole {
		// A whole view counts once a person, on the view the story.seen event kept (a watch heard before its view
		// counts no whole view).
		r, err := a.mart.Collection("post_views").UpdateOne(ctx, bson.M{"_id": e.ID + "/" + e.ViewerUID, "whole": bson.M{"$ne": true}}, bson.M{"$set": bson.M{"whole": true}})
		if err == nil && r.ModifiedCount > 0 {
			inc["whole"] = 1
		}
	}
	if _, err = a.mart.Collection("posts").UpdateOne(ctx, bson.M{"_id": e.ID, "tid": e.TID}, bson.M{"$inc": inc}); err != nil {
		return err
	}
	learn := bson.M{"owners." + e.TID: algorithms.Heat(w, e.At)}
	for _, t := range e.Tags {
		if tagWord.MatchString(t) {
			learn["tags."+t] = algorithms.Heat(w, e.At)
		}
	}
	_, err = a.mart.Collection("reel_taste").UpdateOne(ctx, bson.M{"_id": e.ViewerTID}, bson.M{"$inc": learn}, options.UpdateOne().SetUpsert(true))
	return err
}
