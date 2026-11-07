package app

import (
	"context"
	"crypto/hmac"
	"crypto/sha1"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Voice and video calls, and showing products live on camera. A call is WebRTC between two browsers: sound and
// picture go straight from one to the other (or through a TURN relay from ICE_SERVERS), never through this API.
// The API rings, and passes on the few messages that set a call up (signals), over the Redis pub/sub the live
// updates use:
//   - side a is who rang: a team member calling another, or a customer calling from a shopping link (one that shows
//     "calls") or from a live show invite; side b is the team member who answered.
//   - each side holds a random key for its call (only its hash is stored) and listens on its own channel at
//     /api/public/calls/:id/events?key=; a signal posted with one side's key goes to the other side. Team members
//     use the same public routes, with the key their call or answer returned, so one set of routes serves both.
//   - a ring is announced on the company's live channel ({"area":"call"}), so every open page of the company hears
//     it; a team call rings only the person called, a customer's call everyone who may answer customers.
// A live show invite (status "invite") is not a call: it is a page for one customer, with the products to show,
// from which they ring the company; each ring is a call of its own.

// callsLocked switches calls off for now: every call route answers 423 Locked, nothing rings or is swept, the
// presence the calls page reads is not kept, and shopping links show no call button. Set it to false (and
// callsOn in the frontend's site.ts to true) to bring calls back as they were.
const callsLocked = true

// lockedCall stands in for every call route while calls are locked.
func lockedCall(c *gin.Context) {
	c.AbortWithStatusJSON(http.StatusLocked, gin.H{"error": "Calls are switched off for now."})
}

// callRoute is what a call route runs: its own handlers, or lockedCall alone while calls are locked.
func callRoute(handlers ...gin.HandlerFunc) []gin.HandlerFunc {
	if callsLocked {
		return []gin.HandlerFunc{lockedCall}
	}
	return handlers
}

// shownFields is a shopping link's Show list as visitors get it: without "calls" while calls are locked.
func shownFields(show []string) []string {
	if !callsLocked || !slices.Contains(show, "calls") {
		return show
	}
	return slices.DeleteFunc(slices.Clone(show), func(f string) bool { return f == "calls" })
}

const (
	ringFor           = 60 * time.Second // a call nobody answers in this long is missed
	maxSignal         = 32 << 10         // an offer or answer with its candidates is a few kilobytes
	maxInviteProducts = 30
)

// CallParty is one end of a call: a team member (ID: their user ID) or a visitor, as they gave their name and phone.
type CallParty struct {
	Type  string `bson:"type,omitempty" json:"type"` // team or visitor
	ID    string `bson:"id,omitempty" json:"id,omitempty"`
	Name  string `bson:"name,omitempty" json:"name"`
	Phone string `bson:"phone,omitempty" json:"phone,omitempty"`
}

// Call is one call, or a live show invite. Status: invite, ringing, active, then ended, missed (nobody answered)
// or declined. Token is an invite's key, kept like a link's token so the team can copy its address again.
type Call struct {
	ID         string    `bson:"_id" json:"id"`
	TenantID   string    `bson:"tid" json:"-"`
	Video      bool      `bson:"video,omitempty" json:"video"`
	Status     string    `bson:"status" json:"status"`
	From       CallParty `bson:"from" json:"from"`
	To         CallParty `bson:"to,omitempty" json:"to"`
	LinkID     string    `bson:"lnk_id,omitempty" json:"linkId,omitempty"`
	LinkName   string    `bson:"lnk_n,omitempty" json:"linkName,omitempty"`
	ProductID  string    `bson:"pro_id,omitempty" json:"productId,omitempty"`
	Product    string    `bson:"pro_n,omitempty" json:"product,omitempty"`
	ProductIDs []string  `bson:"pro_ids,omitempty" json:"productIds,omitempty"`
	Note       string    `bson:"note,omitempty" json:"note,omitempty"`
	InviteID   string    `bson:"inv_id,omitempty" json:"inviteId,omitempty"`
	Token      string    `bson:"tok,omitempty" json:"token,omitempty"`
	KeyA       string    `bson:"key_a,omitempty" json:"-"`
	KeyB       string    `bson:"key_b,omitempty" json:"-"`
	CreatedAt  time.Time `bson:"c_at" json:"createdAt"`
	RangAt     time.Time `bson:"ring_at,omitempty" json:"rangAt,omitzero"`
	AnsweredAt time.Time `bson:"ans_at,omitempty" json:"answeredAt,omitzero"`
	EndedAt    time.Time `bson:"end_at,omitempty" json:"endedAt,omitzero"`
	ExpiresAt  time.Time `bson:"exp,omitempty" json:"expiresAt,omitzero"`
}

// callMessage is what a side hears: a signal from the other side (ready, offer, answer, ice), or from the API
// (answered, ended). Type comes first, so a stream can tell an end by its start.
type callMessage struct {
	Type   string          `json:"type"`
	Data   json.RawMessage `json:"data,omitempty"`
	By     string          `json:"by,omitempty"`
	Status string          `json:"status,omitempty"`
}

func callKeyHash(key string) string {
	sum := sha256.Sum256([]byte(key))
	return hex.EncodeToString(sum[:])
}

func (a *App) callChannel(id, side string) string {
	return "annexprime:" + a.cfg.Database + ":call:" + id + ":" + side
}

func otherSide(side string) string {
	if side == "a" {
		return "b"
	}
	return "a"
}

// hereKey marks a team member with the app open in a company: their live stream refreshes it (see liveEvents),
// so the calls page shows who can pick up.
func (a *App) hereKey(tid, uid string) string {
	return "annexprime:" + a.cfg.Database + ":here:" + tid + ":" + uid
}

func (a *App) markHere(tid, uid string) {
	if callsLocked {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	_ = a.redis.Set(ctx, a.hereKey(tid, uid), "1", 70*time.Second).Err()
}

// iceServer is one entry of RTCPeerConnection's iceServers.
type iceServer struct {
	URLs       []string `json:"urls"`
	Username   string   `json:"username,omitempty"`
	Credential string   `json:"credential,omitempty"`
}

// iceServers are the STUN and TURN servers a call's browsers use to reach each other. With TURN_SECRET (coturn's
// use-auth-secret) each call gets a relay password of its own that ends in 12 hours, so one leaked from a
// customer's page relays nothing for long.
func (a *App) iceServers(id string) []iceServer {
	var stun, turn []string
	for _, u := range a.cfg.ICEServers {
		if strings.HasPrefix(u, "turn:") || strings.HasPrefix(u, "turns:") {
			turn = append(turn, u)
		} else {
			stun = append(stun, u)
		}
	}
	out := []iceServer{}
	if len(stun) > 0 {
		out = append(out, iceServer{URLs: stun})
	}
	if len(turn) > 0 {
		user, pass := a.cfg.TurnUser, a.cfg.TurnPassword
		if a.cfg.TurnSecret != "" {
			user = fmt.Sprintf("%d:%s", time.Now().Add(12*time.Hour).Unix(), id)
			mac := hmac.New(sha1.New, []byte(a.cfg.TurnSecret))
			mac.Write([]byte(user))
			pass = base64.StdEncoding.EncodeToString(mac.Sum(nil))
		}
		out = append(out, iceServer{URLs: turn, Username: user, Credential: pass})
	}
	return out
}

// callNews tells the company's open pages about a call: a ring, an answer (the others stop ringing) or its end.
func (a *App) callNews(call Call) {
	call.Token = "" // an invite's key stays off the live channel
	payload, _ := json.Marshal(gin.H{"area": "call", "call": call})
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if err := a.redis.Publish(ctx, a.liveKey(call.TenantID), payload).Err(); err != nil {
		log.Printf("call news for %s failed: %v", call.TenantID, err)
	}
}

// tell sends one message to a side of a call, and says whether that side was listening.
func (a *App) tell(ctx context.Context, id, side string, msg callMessage) (bool, error) {
	payload, err := json.Marshal(msg)
	if err != nil {
		return false, err
	}
	n, err := a.redis.Publish(ctx, a.callChannel(id, side), payload).Result()
	return n > 0, err
}

// callGone says why a call can no longer be joined.
func callGone(call Call) string {
	switch call.Status {
	case "missed":
		return "Nobody answered this call in time"
	case "declined":
		return "This call was declined"
	case "invite":
		return "This is an invite, not a call"
	}
	return "This call has ended"
}

func callMissing(c *gin.Context, err error) {
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "This call was not found. It may have ended.")
		return
	}
	dbError(c, err)
}

// callBySide finds a call by its ID and one side's key, and which side that key is.
func (a *App) callBySide(ctx context.Context, id, key string) (Call, string, error) {
	var call Call
	if _, err := uuid.Parse(id); err != nil || !tokenPattern.MatchString(key) {
		return call, "", mongo.ErrNoDocuments
	}
	h := callKeyHash(key)
	if err := a.db.Collection("calls").FindOne(ctx, bson.M{"_id": id, "status": bson.M{"$ne": "invite"}, "$or": bson.A{bson.M{"key_a": h}, bson.M{"key_b": h}}}).Decode(&call); err != nil {
		return call, "", err
	}
	if call.KeyB == h {
		return call, "b", nil
	}
	return call, "a", nil
}

// finishCall ends a call that rings or is on: put down before an answer, it is missed (the caller gave up) or
// declined (the one called said no); after one, ended. A call already over stays as it is.
func (a *App) finishCall(ctx context.Context, call Call, side string) {
	if call.Status != "ringing" && call.Status != "active" {
		return
	}
	status := "ended"
	if call.Status == "ringing" {
		status = "missed"
		if side == "b" {
			status = "declined"
		}
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	res, err := a.db.Collection("calls").UpdateOne(ctx, bson.M{"_id": call.ID, "status": call.Status}, bson.M{"$set": bson.M{"status": status, "end_at": now}})
	if err != nil {
		log.Printf("ending call %s failed: %v", call.ID, err)
		return
	}
	if res.ModifiedCount == 0 {
		return // the other side ended it first
	}
	call.Status, call.EndedAt = status, now
	a.endNews(ctx, call)
}

// endNews tells both sides and the company's pages that a call is over; a customer nobody answered becomes a notice,
// so someone calls them back.
func (a *App) endNews(ctx context.Context, call Call) {
	for _, side := range []string{"a", "b"} {
		if _, err := a.tell(ctx, call.ID, side, callMessage{Type: "ended", Status: call.Status}); err != nil {
			log.Printf("call %s end news failed: %v", call.ID, err)
		}
	}
	a.callNews(call)
	if call.Status == "missed" && call.From.Type == "visitor" {
		kind := "voice"
		if call.Video {
			kind = "video"
		}
		text := fmt.Sprintf("Missed %s call from %s (%s)", kind, call.From.Name, call.From.Phone)
		if call.Product != "" {
			text += " about " + call.Product
		}
		a.notice(ctx, call.TenantID, text+"; call them back", "/calls", false)
	}
}

// listCalls is the calls page: the company's calls with customers and this person's own team calls, newest first,
// the live show invites still open, and the team members to call, with who has the app open now.
func (a *App) listCalls(c *gin.Context) {
	ctx, tid, me := c.Request.Context(), tenant(c), actor(c)
	calls, invites := []Call{}, []Call{}
	cur, err := a.db.Collection("calls").Find(ctx, bson.M{"tid": tid, "status": bson.M{"$ne": "invite"}, "$or": bson.A{bson.M{"from.type": "visitor"}, bson.M{"from.id": me.ID}, bson.M{"to.id": me.ID}}}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(100))
	if err == nil {
		err = cur.All(ctx, &calls)
	}
	if err == nil && canWrite(me.Role, "customers") {
		cur, err = a.db.Collection("calls").Find(ctx, bson.M{"tid": tid, "status": "invite", "exp": bson.M{"$gt": time.Now().UTC()}}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(50))
		if err == nil {
			err = cur.All(ctx, &invites)
		}
	}
	users := []User{}
	if err == nil {
		cur, err = a.db.Collection("users").Find(ctx, bson.M{"$or": bson.A{bson.M{"tid": tid}, bson.M{"firms": tid}}, "active": true, "del_at": bson.M{"$exists": false}}, options.Find().SetSort(bson.D{{Key: "name", Value: 1}}).SetLimit(200).SetProjection(bson.M{"name": 1, "role": 1}))
		if err == nil {
			err = cur.All(ctx, &users)
		}
	}
	if err != nil {
		dbError(c, err)
		return
	}
	users = slices.DeleteFunc(users, func(u User) bool { return u.ID == me.ID })
	keys := make([]string, len(users))
	for i, u := range users {
		keys[i] = a.hereKey(tid, u.ID)
	}
	here := make([]bool, len(users))
	if len(keys) > 0 {
		// Without Redis the page still lists everyone, only without who is in.
		if values, e := a.redis.MGet(ctx, keys...).Result(); e == nil {
			for i, v := range values {
				here[i] = v != nil
			}
		}
	}
	people := make([]gin.H, len(users))
	for i, u := range users {
		people[i] = gin.H{"id": u.ID, "name": u.Name, "role": u.Role, "online": here[i]}
	}
	ok(c, 200, fmt.Sprintf("%d calls", len(calls)), gin.H{"calls": calls, "invites": invites, "people": people})
}

// startCall rings another team member of the company.
func (a *App) startCall(c *gin.Context) {
	var in struct {
		To    string `json:"to"`
		Video bool   `json:"video"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || in.To == "" || len(in.To) > 64 {
		fail(c, 400, "Choose whom to call")
		return
	}
	ctx, tid, me := c.Request.Context(), tenant(c), actor(c)
	if in.To == me.ID {
		fail(c, 400, "You cannot call yourself")
		return
	}
	var to User
	if err := a.db.Collection("users").FindOne(ctx, bson.M{"_id": in.To, "$or": bson.A{bson.M{"tid": tid}, bson.M{"firms": tid}}, "active": true, "del_at": bson.M{"$exists": false}}).Decode(&to); err != nil {
		if errors.Is(err, mongo.ErrNoDocuments) {
			fail(c, 404, "This team member was not found or cannot sign in")
			return
		}
		dbError(c, err)
		return
	}
	key, now := newToken(), time.Now().UTC().Truncate(time.Millisecond)
	call := Call{ID: uuid.NewString(), TenantID: tid, Video: in.Video, Status: "ringing", From: CallParty{Type: "team", ID: me.ID, Name: me.Name}, To: CallParty{Type: "team", ID: to.ID, Name: to.Name}, KeyA: callKeyHash(key), CreatedAt: now, RangAt: now}
	if _, err := a.db.Collection("calls").InsertOne(ctx, call); err != nil {
		dbError(c, err)
		return
	}
	a.callNews(call)
	ok(c, 201, "Calling "+to.Name, gin.H{"call": call, "key": key, "side": "a", "ice": a.iceServers(call.ID)})
}

// answerCall picks up a ringing call: the first to answer gets it, and the others' pages stop ringing.
func (a *App) answerCall(c *gin.Context) {
	ctx, tid, me := c.Request.Context(), tenant(c), actor(c)
	var call Call
	if err := a.db.Collection("calls").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tid}).Decode(&call); err != nil {
		callMissing(c, err)
		return
	}
	switch {
	case call.Status != "ringing" || time.Since(call.RangAt) > ringFor:
		fail(c, 409, callGone(call))
		return
	case call.From.Type == "team" && call.To.ID != me.ID:
		fail(c, 403, "This call is for "+call.To.Name)
		return
	case call.From.Type == "visitor" && !canWrite(me.Role, "customers"):
		fail(c, 403, "Your role does not answer customer calls")
		return
	}
	key, now := newToken(), time.Now().UTC().Truncate(time.Millisecond)
	who := CallParty{Type: "team", ID: me.ID, Name: me.Name}
	res, err := a.db.Collection("calls").UpdateOne(ctx, bson.M{"_id": call.ID, "tid": tid, "status": "ringing"}, bson.M{"$set": bson.M{"status": "active", "ans_at": now, "key_b": callKeyHash(key), "to": who}})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.ModifiedCount == 0 {
		fail(c, 409, "Someone else answered this call, or it ended")
		return
	}
	call.Status, call.AnsweredAt, call.To = "active", now, who
	if _, err = a.tell(ctx, call.ID, "a", callMessage{Type: "answered", By: me.Name}); err != nil {
		log.Printf("call %s answer news failed: %v", call.ID, err)
	}
	a.callNews(call)
	ok(c, 200, "Connecting", gin.H{"call": call, "key": key, "side": "b", "ice": a.iceServers(call.ID)})
}

// declineCall says no to a team call; a customer's call is declined by not answering it, as someone else may.
func (a *App) declineCall(c *gin.Context) {
	ctx, tid, me := c.Request.Context(), tenant(c), actor(c)
	var call Call
	now := time.Now().UTC().Truncate(time.Millisecond)
	err := a.db.Collection("calls").FindOneAndUpdate(ctx, bson.M{"_id": c.Param("id"), "tid": tid, "status": "ringing", "from.type": "team", "to.id": me.ID}, bson.M{"$set": bson.M{"status": "declined", "end_at": now}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&call)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 409, "This call has ended")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	a.endNews(ctx, call)
	ok(c, 200, "Declined", nil)
}

// createInvite makes a live show invite: a page for one customer with the products to show, from which they call
// the company. Its address carries the invite's key; anyone holding it can ring until it ends.
func (a *App) createInvite(c *gin.Context) {
	if !requireWrite(c, "customers") {
		return
	}
	var in struct {
		Name       string   `json:"name"`
		Phone      string   `json:"phone"`
		Video      bool     `json:"video"`
		Note       string   `json:"note"`
		Hours      int      `json:"hours"`
		ProductIDs []string `json:"productIds"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid invite", err)
		return
	}
	in.Name, in.Phone, in.Note = titleWords(in.Name), strings.TrimSpace(in.Phone), strings.TrimSpace(in.Note)
	if in.Hours == 0 {
		in.Hours = 24
	}
	switch {
	case len([]rune(in.Name)) < 2 || len(in.Name) > 100:
		fail(c, 400, "Enter the customer's name")
		return
	case in.Phone != "" && !validPhone(in.Phone):
		fail(c, 400, "Enter a valid phone number, or leave it blank")
		return
	case len(in.Note) > 500:
		fail(c, 400, "Keep the note under 500 characters")
		return
	case in.Hours < 1 || in.Hours > 168:
		fail(c, 400, "An invite stays open for 1 hour to 7 days")
		return
	}
	ids := slices.Compact(slices.Sorted(slices.Values(cleanList(in.ProductIDs))))
	if len(ids) > maxInviteProducts {
		fail(c, 400, fmt.Sprintf("Choose up to %d products", maxInviteProducts))
		return
	}
	ctx, tid, me := c.Request.Context(), tenant(c), actor(c)
	found, err := a.recordsByID(ctx, tid, "products", ids)
	if err != nil {
		dbError(c, err)
		return
	}
	if len(found) != len(ids) {
		fail(c, 400, "A product was not found. It may have been deleted.")
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	invite := Call{ID: uuid.NewString(), TenantID: tid, Video: in.Video, Status: "invite", From: CallParty{Type: "visitor", Name: in.Name, Phone: in.Phone}, To: CallParty{Type: "team", ID: me.ID, Name: me.Name}, ProductIDs: ids, Note: in.Note, Token: newToken(), CreatedAt: now, ExpiresAt: now.Add(time.Duration(in.Hours) * time.Hour)}
	if _, err = a.db.Collection("calls").InsertOne(ctx, invite); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 201, "Invite ready for "+in.Name, invite)
}

// endInvite closes an invite before its time: its page stops ringing.
func (a *App) endInvite(c *gin.Context) {
	if !requireWrite(c, "customers") {
		return
	}
	res, err := a.db.Collection("calls").UpdateOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c), "status": "invite"}, bson.M{"$set": bson.M{"exp": time.Now().UTC().Truncate(time.Millisecond)}})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.MatchedCount == 0 {
		fail(c, 404, "Invite not found")
		return
	}
	ok(c, 200, "Invite closed", nil)
}

// visitorIn is who a customer says they are when they call.
type visitorIn struct {
	Name      string `json:"name"`
	Phone     string `json:"phone"`
	Video     bool   `json:"video"`
	ProductID string `json:"productId"`
	Key       string `json:"key"`
}

func (in *visitorIn) valid(c *gin.Context) bool {
	in.Name, in.Phone = titleWords(in.Name), strings.TrimSpace(in.Phone)
	if len([]rune(in.Name)) < 2 || len(in.Name) > 100 || !validPhone(in.Phone) || len(in.ProductID) > 64 {
		fail(c, 400, "Enter your name and a valid phone number, so the shop can call you back")
		return false
	}
	return true
}

// ring saves a customer's call and rings the company; the caller gets its key (side a). When nobody who answers
// customers has the app open, the call is missed at once, and the notice asks the team to call back.
func (a *App) ring(c *gin.Context, call Call) {
	ctx := c.Request.Context()
	key, now := newToken(), time.Now().UTC().Truncate(time.Millisecond)
	call.ID, call.Status, call.KeyA, call.CreatedAt, call.RangAt = uuid.NewString(), "ringing", callKeyHash(key), now, now
	if _, err := a.db.Collection("calls").InsertOne(ctx, call); err != nil {
		dbError(c, err)
		return
	}
	if !a.anyoneIn(ctx, call.TenantID) {
		a.finishCall(ctx, call, "a")
		fail(c, 409, "Nobody can take calls right now. We have your number and will call you back.")
		return
	}
	a.callNews(call)
	ok(c, 201, "Calling", gin.H{"id": call.ID, "key": key, "video": call.Video, "ice": a.iceServers(call.ID)})
}

// anyoneIn says whether someone who answers customers has the app open in the company. When it cannot tell
// (Redis is down), it says yes and lets the call ring.
func (a *App) anyoneIn(ctx context.Context, tid string) bool {
	users := []User{}
	cur, err := a.db.Collection("users").Find(ctx, bson.M{"$or": bson.A{bson.M{"tid": tid}, bson.M{"firms": tid}}, "active": true, "role": bson.M{"$ne": "viewer"}, "del_at": bson.M{"$exists": false}}, options.Find().SetLimit(200).SetProjection(bson.M{"_id": 1}))
	if err != nil || cur.All(ctx, &users) != nil {
		return true
	}
	keys := make([]string, len(users))
	for i, u := range users {
		keys[i] = a.hereKey(tid, u.ID)
	}
	if len(keys) == 0 {
		return false
	}
	values, err := a.redis.MGet(ctx, keys...).Result()
	if err != nil {
		return true
	}
	return slices.ContainsFunc(values, func(v any) bool { return v != nil })
}

// callShop is a customer on a shopping link calling the shop, about one of its products or none.
func (a *App) callShop(c *gin.Context) {
	link := c.MustGet("link").(Link)
	if link.Type != "shop" || !slices.Contains(link.Show, "calls") {
		fail(c, 404, "This shop takes no calls here")
		return
	}
	var in visitorIn
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid call", err)
		return
	}
	if !in.valid(c) {
		return
	}
	call := Call{TenantID: link.TenantID, Video: in.Video, From: CallParty{Type: "visitor", Name: in.Name, Phone: in.Phone}, LinkID: link.ID, LinkName: link.Name}
	if in.ProductID != "" {
		rows, err := a.findRecords(c.Request.Context(), "products", bson.M{"$and": bson.A{shopFilter(link), bson.M{"_id": in.ProductID}}}, options.Find().SetLimit(1).SetProjection(bson.M{"name": 1}))
		if err != nil {
			dbError(c, err)
			return
		}
		if len(rows) > 0 {
			call.ProductID, call.Product = rows[0].ID, rows[0].Name
		}
	}
	a.ring(c, call)
}

// openInvite loads an invite by its ID and key; one past its time is gone.
func (a *App) openInvite(c *gin.Context, key string) (Call, bool) {
	var invite Call
	if _, err := uuid.Parse(c.Param("id")); err != nil || !tokenPattern.MatchString(key) {
		fail(c, 404, "This invite was not found. Ask the business for a new one.")
		return invite, false
	}
	err := a.db.Collection("calls").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "status": "invite", "tok": key}).Decode(&invite)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "This invite was not found. Ask the business for a new one.")
		return invite, false
	}
	if err != nil {
		dbError(c, err)
		return invite, false
	}
	if !invite.ExpiresAt.After(time.Now()) {
		fail(c, 410, "This invite has ended. Ask the business for a new one.")
		return invite, false
	}
	return invite, true
}

// inviteProduct is what a customer sees of a product on their invite.
type inviteProduct struct {
	ID       string   `json:"id"`
	Name     string   `json:"name"`
	Code     string   `json:"code,omitempty"`
	Category string   `json:"category,omitempty"`
	Group    string   `json:"group,omitempty"`
	Purity   string   `json:"purity,omitempty"`
	Images   []string `json:"images,omitempty"`
}

// invitePage is a live show invite as its customer sees it: the business, who invited them, and the products.
func (a *App) invitePage(c *gin.Context) {
	invite, valid := a.openInvite(c, c.Query("key"))
	if !valid {
		return
	}
	ctx := c.Request.Context()
	var company Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": invite.TenantID}).Decode(&company); err != nil {
		dbError(c, err)
		return
	}
	found, err := a.recordsByID(ctx, invite.TenantID, "products", invite.ProductIDs)
	if err != nil {
		dbError(c, err)
		return
	}
	products := []inviteProduct{}
	for _, id := range invite.ProductIDs {
		if p, here := found[id]; here {
			products = append(products, inviteProduct{ID: p.ID, Name: p.Name, Code: p.Code, Category: p.Category, Group: p.Group, Purity: p.Purity, Images: p.Images})
		}
	}
	ok(c, 200, "Live show", gin.H{"seller": sellerOf(company), "name": invite.From.Name, "phone": invite.From.Phone, "by": invite.To.Name, "video": invite.Video, "note": invite.Note, "expiresAt": invite.ExpiresAt, "products": products})
}

// inviteImage serves a photo of one of an invite's products, and no other image of the company.
func (a *App) inviteImage(c *gin.Context) {
	invite, valid := a.openInvite(c, c.Query("key"))
	if !valid {
		return
	}
	ctx, id := c.Request.Context(), c.Param("img")
	found, err := a.recordsByID(ctx, invite.TenantID, "products", invite.ProductIDs)
	if err != nil {
		dbError(c, err)
		return
	}
	shown := false
	for _, p := range found {
		shown = shown || slices.Contains(p.Images, id)
	}
	if !shown {
		fail(c, 404, "Image not found")
		return
	}
	var img Image
	if err = a.db.Collection("images").FindOne(ctx, bson.M{"_id": id, "tid": invite.TenantID}).Decode(&img); err != nil {
		dbError(c, err)
		return
	}
	f, err := a.openUpload(img.Path)
	if err != nil {
		fail(c, 404, "Image not found")
		return
	}
	defer f.Close()
	c.Header("Content-Type", img.Type)
	c.Header("Cache-Control", "private, max-age=3600")
	http.ServeContent(c.Writer, c.Request, "", img.CreatedAt, f)
}

// ringInvite is the customer on their invite calling the company; each ring is a new call.
func (a *App) ringInvite(c *gin.Context) {
	var in visitorIn
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid call", err)
		return
	}
	invite, valid := a.openInvite(c, in.Key)
	if !valid {
		return
	}
	// The name and phone the team typed stand unless the customer gives their own.
	if in.Name == "" {
		in.Name = invite.From.Name
	}
	if in.Phone == "" {
		in.Phone = invite.From.Phone
	}
	if !in.valid(c) {
		return
	}
	note := "Invited by " + invite.To.Name
	if invite.Note != "" {
		note += ": " + invite.Note
	}
	a.ring(c, Call{TenantID: invite.TenantID, Video: in.Video, From: CallParty{Type: "visitor", Name: in.Name, Phone: in.Phone}, To: CallParty{Type: "team", ID: invite.To.ID, Name: invite.To.Name}, ProductIDs: invite.ProductIDs, Note: note, InviteID: invite.ID})
}

// callEvents streams what the other side and the API send to one side of a call, until the call ends.
func (a *App) callEvents(c *gin.Context) {
	call, side, err := a.callBySide(c.Request.Context(), c.Param("id"), c.Query("key"))
	if err != nil {
		callMissing(c, err)
		return
	}
	if call.Status != "ringing" && call.Status != "active" {
		fail(c, 410, callGone(call))
		return
	}
	a.stream(c, "call:"+call.ID+":"+side, a.callChannel(call.ID, side), "Calls are unavailable right now", func(payload string) bool {
		return strings.HasPrefix(payload, `{"type":"ended"`)
	})
}

// callSignal passes one signal to the other side: ready (the side that answered listens), offer, answer or ice.
// heard says whether the other side was listening, so the page sends it again when it was not.
func (a *App) callSignal(c *gin.Context) {
	var in struct {
		Key  string          `json:"key"`
		Type string          `json:"type"`
		Data json.RawMessage `json:"data"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || !slices.Contains([]string{"ready", "offer", "answer", "ice"}, in.Type) || len(in.Data) > maxSignal {
		fail(c, 400, "Invalid call message")
		return
	}
	ctx := c.Request.Context()
	call, side, err := a.callBySide(ctx, c.Param("id"), in.Key)
	if err != nil {
		callMissing(c, err)
		return
	}
	if call.Status != "active" {
		fail(c, 410, callGone(call))
		return
	}
	heard, err := a.tell(ctx, call.ID, otherSide(side), callMessage{Type: in.Type, Data: in.Data})
	if err != nil {
		fail(c, 503, "Calls are unavailable right now")
		return
	}
	ok(c, 200, "Sent", gin.H{"heard": heard})
}

// callEnd is either side putting the call down.
func (a *App) callEnd(c *gin.Context) {
	var in struct {
		Key string `json:"key"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Invalid call message")
		return
	}
	call, side, err := a.callBySide(c.Request.Context(), c.Param("id"), in.Key)
	if err != nil {
		callMissing(c, err)
		return
	}
	a.finishCall(c.Request.Context(), call, side)
	ok(c, 200, "Call ended", nil)
}

// autoEndCalls marks calls nobody answered as missed (the caller's page may have closed while it rang), and ends
// calls left on for half a day (both pages gone without putting down).
func (a *App) autoEndCalls() {
	tick := time.NewTicker(20 * time.Second)
	defer tick.Stop()
	for {
		select {
		case <-a.quit:
			return
		case <-tick.C:
			safely("call sweep", a.sweepCalls)
		}
	}
}

func (a *App) sweepCalls() {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	now := time.Now().UTC()
	cur, err := a.db.Collection("calls").Find(ctx, bson.M{"$or": bson.A{bson.M{"status": "ringing", "ring_at": bson.M{"$lt": now.Add(-ringFor)}}, bson.M{"status": "active", "ans_at": bson.M{"$lt": now.Add(-12 * time.Hour)}}}}, options.Find().SetLimit(500))
	if err != nil {
		log.Printf("call sweep: %v", err)
		return
	}
	calls := []Call{}
	if err = cur.All(ctx, &calls); err != nil {
		log.Printf("call sweep: %v", err)
		return
	}
	for _, call := range calls {
		a.finishCall(ctx, call, "a")
	}
}
