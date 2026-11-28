package app

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"regexp"
	"slices"
	"strings"
	"time"
	"unicode/utf8"

	"annexprime/backend/internal/algorithms"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Following, as on Instagram, between businesses. A business follows another from its profile, a reel or a list; the
// other then sees Follow back. Its feed (reels, stories, hashtags) then carries the businesses it follows beside its
// network (posts.go).
//
// Who sees a profile: every business on AnnexOne, unless the profile is private (profiles.private, Edit profile). A
// private profile shows only to its network (customers and suppliers on AnnexOne) and to the businesses it follows:
// following back opens it. Following, unfollowing and the profile's settings take write access to posts; the
// follow and its notice go through an event (kafka.go, topicSocial).

const (
	maxBio      = 300
	pageOfCards = 50
)

// ProfileSettings is a business's own profile settings; a business without a document is public with no bio.
type ProfileSettings struct {
	ID      string `bson:"_id" json:"-"`
	Private bool   `bson:"private,omitempty" json:"private"`
	Bio     string `bson:"bio,omitempty" json:"bio"`
	// Link: one web address the profile shows under its bio (its website, a catalogue), http or https.
	Link string    `bson:"link,omitempty" json:"link"`
	At   time.Time `bson:"u_at,omitempty" json:"-"`
}

// Follow is one business following another (_id "<follower>/<followed>").
type Follow struct {
	ID   string    `bson:"_id"`
	From string    `bson:"a"`
	To   string    `bson:"b"`
	By   string    `bson:"by,omitempty"`
	At   time.Time `bson:"at"`
}

func followID(from, to string) string { return from + "/" + to }

// following is the businesses tid follows, sorted.
func (a *App) following(ctx context.Context, tid string) ([]string, error) {
	out := []string{}
	err := a.mart.Collection("follows").Distinct(ctx, "b", bson.M{"a": tid}).Decode(&out)
	slices.Sort(out)
	return out, err
}

// followers is the businesses that follow tid, sorted.
func (a *App) followers(ctx context.Context, tid string) ([]string, error) {
	out := []string{}
	err := a.mart.Collection("follows").Distinct(ctx, "a", bson.M{"b": tid}).Decode(&out)
	slices.Sort(out)
	return out, err
}

// privateProfiles is every business whose profile is private, sorted; kept a minute in Redis.
func (a *App) privateProfiles(ctx context.Context) ([]string, error) {
	key := "annexprime:" + a.cfg.Database + ":private-profiles"
	if raw, err := a.redis.SMembers(ctx, key).Result(); err == nil && len(raw) > 0 {
		out := slices.DeleteFunc(raw, func(s string) bool { return s == "-" })
		slices.Sort(out)
		return out, nil
	}
	out := []string{}
	if err := a.mart.Collection("profiles").Distinct(ctx, "_id", bson.M{"private": true}).Decode(&out); err != nil {
		return nil, err
	}
	slices.Sort(out)
	members := []any{"-"} // marks the set as read, empty or not
	for _, s := range out {
		members = append(members, s)
	}
	pipe := a.redis.TxPipeline()
	pipe.Del(ctx, key)
	pipe.SAdd(ctx, key, members...)
	pipe.Expire(ctx, key, time.Minute)
	_, _ = pipe.Exec(ctx)
	return out, nil
}

func (a *App) forgetPrivate(ctx context.Context) {
	_ = a.redis.Del(ctx, "annexprime:"+a.cfg.Database+":private-profiles").Err()
}

func has(sorted []string, id string) bool { _, found := slices.BinarySearch(sorted, id); return found }

// audience is what reader may see: its network, the businesses it follows, those following it back, and the private
// profiles (any business not among them that is private stays out).
type audience struct {
	me        string
	network   postNetwork
	following []string // reader follows them
	followers []string // they follow reader
	private   []string
	blocking  []string // reader blocked them (annexmart.go)
	blockedBy []string // they blocked reader
}

func (a *App) audienceOf(ctx context.Context, reader string) (audience, error) {
	var x audience
	var err error
	x.me = reader
	if x.network, err = a.network(ctx, reader); err != nil {
		return x, err
	}
	if x.following, err = a.following(ctx, reader); err != nil {
		return x, err
	}
	if x.followers, err = a.followers(ctx, reader); err != nil {
		return x, err
	}
	if x.private, err = a.privateProfiles(ctx); err != nil {
		return x, err
	}
	x.blocking, x.blockedBy, err = a.blocksOf(ctx, reader)
	return x, err
}

// sees: its own, its network's, any public profile's, and a private one's that follows the reader; never a business
// that blocked it or that it blocked.
func (x audience) sees(owner string) bool {
	if owner != x.me && (has(x.blocking, owner) || has(x.blockedBy, owner)) {
		return false
	}
	return owner == x.me || x.network.has(owner) || !has(x.private, owner) || has(x.followers, owner)
}

// close is the businesses whose stories and posts reach the reader without searching: its network and those it
// follows (that it may see), sorted.
func (x audience) close() []string {
	out := slices.Clone(x.network.Companies)
	for _, id := range x.following {
		if x.sees(id) && !slices.Contains(out, id) {
			out = append(out, id)
		}
	}
	slices.Sort(out)
	return out
}

// visibleFilter limits a posts query to what the reader may see: its close ones, and every public profile.
func (x audience) visibleFilter() bson.M {
	out := bson.M{"$or": bson.A{bson.M{"tid": bson.M{"$in": append(x.close(), x.me)}}, bson.M{"tid": bson.M{"$nin": x.private}}}}
	if hidden := append(slices.Clone(x.blocking), x.blockedBy...); len(hidden) > 0 {
		out = bson.M{"$and": bson.A{out, bson.M{"tid": bson.M{"$nin": hidden}}}}
	}
	return out
}

// canSee says whether reader's people may see owner's profile and posts.
func (a *App) canSee(ctx context.Context, reader, owner string) (bool, error) {
	if reader == owner {
		return true, nil
	}
	x, err := a.audienceOf(ctx, reader)
	return err == nil && x.sees(owner), err
}

// relation is how the reader stands with a business, for its buttons.
type relation struct {
	Following bool `json:"following"`  // the reader follows it
	FollowsMe bool `json:"followsYou"` // it follows the reader: Follow back
	Network   bool `json:"network"`    // a customer or supplier on AnnexOne
}

func (x audience) relation(id string) relation {
	return relation{Following: has(x.following, id), FollowsMe: has(x.followers, id), Network: x.network.has(id)}
}

// businessCard is a business in a list: who it is and how the reader stands with it.
type businessCard struct {
	companyCard
	relation
	Mine      bool  `json:"mine,omitempty"`
	Followers int64 `json:"followers,omitempty"`
}

func (a *App) businessCards(ctx context.Context, x audience, ids []string) ([]businessCard, error) {
	cards, err := a.companyCards(ctx, ids)
	if err != nil {
		return nil, err
	}
	out := []businessCard{}
	for _, id := range ids {
		if card, found := cards[id]; found && x.sees(id) {
			out = append(out, businessCard{companyCard: card, relation: x.relation(id), Mine: id == x.me})
		}
	}
	return out, nil
}

// followCounts is how many follow a business, and how many it follows.
func (a *App) followCounts(ctx context.Context, tid string) (followers, following int64, err error) {
	if followers, err = a.mart.Collection("follows").CountDocuments(ctx, bson.M{"b": tid}); err != nil {
		return
	}
	following, err = a.mart.Collection("follows").CountDocuments(ctx, bson.M{"a": tid})
	return
}

// profileSettings reads a business's settings; none is public, no bio.
func (a *App) profileSettings(ctx context.Context, tid string) (ProfileSettings, error) {
	p := ProfileSettings{ID: tid}
	err := a.mart.Collection("profiles").FindOne(ctx, bson.M{"_id": tid}).Decode(&p)
	if errors.Is(err, mongo.ErrNoDocuments) {
		err = nil
	}
	return p, err
}

// saveProfileSettings: PUT /posts/profile {private, bio}.
func (a *App) saveProfileSettings(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	var in struct {
		Private bool   `json:"private"`
		Bio     string `json:"bio"`
		Link    string `json:"link"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid profile", err)
		return
	}
	in.Bio = strings.TrimSpace(in.Bio)
	if utf8.RuneCountInString(in.Bio) > maxBio {
		fail(c, 400, "A bio is at most 300 characters")
		return
	}
	link, good := cleanLink(in.Link)
	if !good {
		fail(c, 400, "The link is a web address such as https://example.com, up to 200 characters")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	before, err := a.profileSettings(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	after := ProfileSettings{ID: tid, Private: in.Private, Bio: in.Bio, Link: link, At: time.Now().UTC().Truncate(time.Millisecond)}
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.mart.Collection("profiles").ReplaceOne(ctx, bson.M{"_id": tid}, after, options.Replace().SetUpsert(true)); e != nil {
			return e
		}
		detail := "Public profile"
		if after.Private {
			detail = "Private profile"
		}
		return a.auditChange(ctx, c, "edited profile", "posts", tid, detail, before, after)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.forgetPrivate(ctx)
	ok(c, 200, map[bool]string{true: "Your profile is private: only your customers, suppliers and the businesses you follow see it", false: "Your profile is public on AnnexOne"}[after.Private], after)
}

// follow: POST /posts/follow/:tid. Any business may be followed; following a private one opens nothing to the follower
// until it follows back (audience.sees).
func (a *App) follow(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	ctx, me, to := c.Request.Context(), tenant(c), c.Param("tid")
	if _, err := uuid.Parse(to); err != nil || to == me {
		fail(c, 400, "Choose another business to follow")
		return
	}
	cards, err := a.companyCards(ctx, []string{to})
	if err != nil {
		dbError(c, err)
		return
	}
	card, found := cards[to]
	if !found || a.blockedEither(ctx, me, to) {
		fail(c, 404, "Business not found")
		return
	}
	if n, e := a.mart.Collection("follows").CountDocuments(ctx, bson.M{"a": me}); e != nil || n >= 7500 {
		if e != nil {
			dbError(c, e)
		} else {
			fail(c, 400, "You follow 7,500 businesses, the most there can be")
		}
		return
	}
	u := actor(c)
	f := Follow{ID: followID(me, to), From: me, To: to, By: u.ID, At: time.Now().UTC().Truncate(time.Millisecond)}
	res, err := a.mart.Collection("follows").UpdateOne(ctx, bson.M{"_id": f.ID}, bson.M{"$setOnInsert": f}, options.UpdateOne().SetUpsert(true))
	if err != nil {
		dbError(c, err)
		return
	}
	if res.UpsertedCount > 0 {
		_ = a.auditChange(ctx, c, "followed", "posts", to, card.Name, nil, nil)
		a.emit(topicSocial, Event{Type: "follow.created", TID: me, UID: u.ID, ID: to})
	}
	back, _ := a.mart.Collection("follows").CountDocuments(ctx, bson.M{"_id": followID(to, me)})
	ok(c, 200, "Following "+card.Name, relation{Following: true, FollowsMe: back > 0})
}

// unfollow: DELETE /posts/follow/:tid.
func (a *App) unfollow(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	ctx, me, to := c.Request.Context(), tenant(c), c.Param("tid")
	res, err := a.mart.Collection("follows").DeleteOne(ctx, bson.M{"_id": followID(me, to)})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.DeletedCount > 0 {
		_ = a.auditChange(ctx, c, "unfollowed", "posts", to, "", nil, nil)
		a.emit(topicSocial, Event{Type: "follow.removed", TID: me, UID: actor(c).ID, ID: to})
	}
	back, _ := a.mart.Collection("follows").CountDocuments(ctx, bson.M{"_id": followID(to, me)})
	ok(c, 200, "Unfollowed", relation{Following: false, FollowsMe: back > 0})
}

// removeFollower: DELETE /posts/followers/:tid, a business no longer following this one.
func (a *App) removeFollower(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	ctx, me, from := c.Request.Context(), tenant(c), c.Param("tid")
	res, err := a.mart.Collection("follows").DeleteOne(ctx, bson.M{"_id": followID(from, me)})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.DeletedCount > 0 {
		_ = a.auditChange(ctx, c, "removed follower", "posts", from, "", nil, nil)
		a.emit(topicSocial, Event{Type: "follow.removed", TID: from, ID: me})
	}
	ok(c, 200, "Removed", nil)
}

// followList: GET /posts/profile/:tid/follows?list=followers|following&page=, the businesses on either side, newest first.
func (a *App) followList(c *gin.Context) {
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
	mine, theirs := "a", "b" // following: the follows tid made
	if c.Query("list") == "followers" {
		mine, theirs = "b", "a"
	}
	var rows []Follow
	cur, err := a.mart.Collection("follows").Find(ctx, bson.M{mine: tid}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(1000))
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	ids := []string{}
	for _, f := range rows {
		ids = append(ids, map[string]string{"a": f.From, "b": f.To}[theirs])
	}
	cards, err := a.businessCards(ctx, x, ids)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Businesses", cards)
}

var regexMeta = regexp.MustCompile(`[.*+?^${}()|\[\]\\]`)

// discover: GET /posts/discover?q=. With q, businesses it may see by name or city. Without, suggestions: those
// following it that it does not follow back first, then its network, then businesses in its state, most followed first.
func (a *App) discover(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	var self Company
	if err = a.readCompany(ctx, me, &self); err != nil {
		dbError(c, err)
		return
	}
	q := strings.TrimSpace(c.Query("q"))
	ids := []string{}
	add := func(list ...string) {
		for _, id := range list {
			if id != me && !slices.Contains(ids, id) && x.sees(id) {
				ids = append(ids, id)
			}
		}
	}
	if q != "" {
		if utf8.RuneCountInString(q) > 60 {
			fail(c, 400, "Search with up to 60 characters")
			return
		}
		pattern := regexMeta.ReplaceAllString(q, `\$0`)
		found := []string{}
		// A business by its name, its city, its handle (the company ID, @slug) or its owner's username.
		handle := regexMeta.ReplaceAllString(strings.TrimPrefix(strings.ToLower(q), "@"), `\$0`)
		owners := []string{}
		if handle != "" {
			_ = a.db.Collection("users").Distinct(ctx, "tid", bson.M{"uname": bson.M{"$regex": "^" + handle, "$options": "i"}, "role": "owner"}).Decode(&owners)
		}
		cur, err := a.db.Collection("companies").Find(ctx, bson.M{"$or": bson.A{bson.M{"name": bson.M{"$regex": pattern, "$options": "i"}}, bson.M{"city": bson.M{"$regex": "^" + pattern, "$options": "i"}}, bson.M{"slug": bson.M{"$regex": "^" + handle, "$options": "i"}}, bson.M{"uname": bson.M{"$regex": "^" + handle, "$options": "i"}}, bson.M{"_id": bson.M{"$in": owners}}}},
			options.Find().SetProjection(bson.M{"_id": 1}).SetLimit(200))
		var rows []companyCard
		if err == nil {
			err = cur.All(ctx, &rows)
		}
		if err != nil {
			dbError(c, err)
			return
		}
		for _, r := range rows {
			found = append(found, r.ID)
		}
		add(found...)
	} else {
		back := slices.DeleteFunc(slices.Clone(x.followers), func(id string) bool { return has(x.following, id) })
		add(back...)
		add(slices.DeleteFunc(slices.Clone(x.network.Companies), func(id string) bool { return has(x.following, id) })...)
		if self.State != "" {
			// The most followed businesses of the state, then the newest.
			nearby, err := a.mostFollowed(ctx)
			if err != nil {
				dbError(c, err)
				return
			}
			var inState []companyCard
			cur, err := a.db.Collection("companies").Find(ctx, bson.M{"state": self.State, "_id": bson.M{"$ne": me}}, options.Find().SetProjection(bson.M{"_id": 1}).SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(300))
			if err == nil {
				err = cur.All(ctx, &inState)
			}
			if err != nil {
				dbError(c, err)
				return
			}
			state := map[string]bool{}
			for _, s := range inState {
				state[s.ID] = true
			}
			for _, id := range nearby {
				if state[id] && !has(x.following, id) {
					add(id)
				}
			}
			for _, s := range inState {
				if !has(x.following, s.ID) {
					add(s.ID)
				}
			}
		}
	}
	if len(ids) > pageOfCards {
		ids = ids[:pageOfCards]
	}
	cards, err := a.businessCards(ctx, x, ids)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Businesses", cards)
}

// mostFollowed is the 500 most followed businesses on AnnexOne, most first. It counts every follow there is, the same for
// every reader, so it is worked out once every few minutes (Redis) instead of on each Discover.
func (a *App) mostFollowed(ctx context.Context) ([]string, error) {
	key := "annexprime:" + a.cfg.Database + ":most-followed"
	if raw, err := a.redis.Get(ctx, key).Bytes(); err == nil {
		var ids []string
		if json.Unmarshal(raw, &ids) == nil {
			return ids, nil
		}
	}
	cur, err := a.mart.Collection("follows").Aggregate(ctx, mongo.Pipeline{
		{{Key: "$group", Value: bson.M{"_id": "$b", "n": bson.M{"$sum": 1}}}},
		{{Key: "$sort", Value: bson.D{{Key: "n", Value: -1}}}},
		{{Key: "$limit", Value: 500}},
	})
	var top []struct {
		ID string `bson:"_id"`
	}
	if err == nil {
		err = cur.All(ctx, &top)
	}
	if err != nil {
		return nil, err
	}
	ids := make([]string, 0, len(top))
	for _, t := range top {
		ids = append(ids, t.ID)
	}
	if raw, e := json.Marshal(ids); e == nil {
		_ = a.redis.Set(ctx, key, raw, 5*time.Minute).Err()
	}
	return ids, nil
}

// followChanged handles follow.created and follow.removed: the followed business hears of a new follower (a notice,
// once a day per follower), both companies' pages reload, and a follow adds to the follower's taste for reels.
func (a *App) followChanged(ctx context.Context, e Event) error {
	if e.Type == "follow.created" {
		names, err := a.companyCards(ctx, []string{e.TID, e.ID})
		if err != nil {
			return err
		}
		from := cmp.Or(names[e.TID].Name, "A business")
		// One notice a day a follower, so following, unfollowing and following again does not flood the bell.
		key := "annexprime:" + a.cfg.Database + ":follow-notice:" + e.TID + ":" + e.ID
		if fresh, err := a.redis.SetNX(ctx, key, "1", 24*time.Hour).Result(); err == nil && fresh {
			back, _ := a.mart.Collection("follows").CountDocuments(ctx, bson.M{"_id": followID(e.ID, e.TID)})
			text := from + " started following you"
			if back > 0 {
				text = from + " followed you back"
			}
			a.notice(ctx, e.ID, Notice{Kind: noticeSocial, Text: text, Link: "/profile/"+e.TID, From: from}, false)
		}
		if _, err := a.mart.Collection("reel_taste").UpdateOne(ctx, bson.M{"_id": e.TID}, bson.M{"$inc": bson.M{"owners." + e.ID: algorithms.Heat(algorithms.WeightFollow, e.At)}}, options.UpdateOne().SetUpsert(true)); err != nil {
			return err
		}
	}
	a.changed(e.TID, "follows", "")
	a.changed(e.ID, "follows", "")
	return nil
}
