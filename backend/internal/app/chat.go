package app

import (
	"cmp"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"errors"
	"fmt"
	"log"
	"net/http"
	"os"
	"slices"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Messages between businesses on AnnexOne, as Instagram's direct messages: text with emoji, photos, posts and reels
// sent on, replies, a reaction from each side and unsending. A business writes to any business whose profile it may
// see (follows.go); an existing conversation stays open to both. Everyone of the company reads its messages; anyone
// but a viewer writes, under their own name.
//
// Text is kept sealed with AES-256-GCM under a key derived from the server's key (MPIN_KEY), bound to its message,
// so a database copy alone does not read it. Sending stores the message; the fan-out (both companies' pages, the
// other's notice) goes through an event (kafka.go, topicChat), as do reads, reactions and unsends.

const (
	maxChatText    = 4000
	pageOfMessages = 40
	maxChats       = 200
)

var chatReactions = []string{"❤️", "😂", "😮", "😢", "🙏", "👍", "🔥", "🎉", "💎", "👏"}

// Chat is one conversation between two businesses: _id "<a>|<b>", the two IDs sorted.
type Chat struct {
	ID      string               `bson:"_id"`
	Members []string             `bson:"m"`
	Last    string               `bson:"last,omitempty"` // the last message
	At      time.Time            `bson:"at"`             // when it was sent
	Read    map[string]time.Time `bson:"read,omitempty"` // each business: read up to
	By      string               `bson:"by"`             // the business that wrote first
	Created time.Time            `bson:"c_at"`
}

func chatID(x, y string) string {
	if x > y {
		x, y = y, x
	}
	return x + "|" + y
}

// ChatMessage is one message. Sealed holds its text (seal); Media a photo, Post a post or reel sent on.
type ChatMessage struct {
	ID       string            `bson:"_id" json:"id"`
	Chat     string            `bson:"cid" json:"-"`
	From     string            `bson:"from" json:"from"`
	By       string            `bson:"uid" json:"-"`
	ByName   string            `bson:"by_n,omitempty" json:"byName,omitempty"`
	Kind     string            `bson:"kind" json:"kind"` // text, photo, post or file (a PDF, sendfile.go)
	FileName string            `bson:"fname,omitempty" json:"fileName,omitempty"`
	Sealed   []byte            `bson:"enc,omitempty" json:"-"`
	Media    *PostMedia        `bson:"media,omitempty" json:"-"`
	Post     string            `bson:"post,omitempty" json:"-"`
	Reply    string            `bson:"reply,omitempty" json:"replyTo,omitempty"`
	React    map[string]string `bson:"react,omitempty" json:"reactions,omitempty"` // business → emoji
	At       time.Time         `bson:"at" json:"at"`
	Unsent   bool              `bson:"del,omitempty" json:"unsent,omitempty"`
	Text     string            `bson:"-" json:"text"`
	Photo    bool              `bson:"-" json:"photo,omitempty"`
	Mine     bool              `bson:"-" json:"mine"`
	Shared   *sharedPost       `bson:"-" json:"shared,omitempty"`
	Replying *replyCard        `bson:"-" json:"reply,omitempty"`
}

// sharedPost is a post or reel as a message shows it, when the reader may see it.
type sharedPost struct {
	ID       string `json:"id"`
	Kind     string `json:"kind"`
	TID      string `json:"tid"`
	Company  string `json:"company"`
	Logo     string `json:"logo,omitempty"`
	Caption  string `json:"caption,omitempty"`
	Thumb    bool   `json:"thumb"`
	Video    bool   `json:"video"`
	Gone     bool   `json:"gone,omitempty"`
	Unseen   bool   `json:"private,omitempty"`
	Expired  bool   `json:"expired,omitempty"`
	Original string `json:"-"`
}

type replyCard struct {
	ID   string `json:"id"`
	Mine bool   `json:"mine"`
	Text string `json:"text"`
}

// chatAEAD is AES-256-GCM under HMAC-SHA256(MPIN_KEY, purpose).
func (a *App) chatAEAD() (cipher.AEAD, error) {
	mac := hmac.New(sha256.New, a.pinSecret)
	mac.Write([]byte("annexprime chat messages v1"))
	block, err := aes.NewCipher(mac.Sum(nil))
	if err != nil {
		return nil, err
	}
	return cipher.NewGCM(block)
}

// seal encrypts a message's text, bound to its ID, as nonce‖ciphertext.
func (a *App) seal(id, text string) ([]byte, error) {
	if text == "" {
		return nil, nil
	}
	g, err := a.chatAEAD()
	if err != nil {
		return nil, err
	}
	nonce := make([]byte, g.NonceSize())
	if _, err = rand.Read(nonce); err != nil {
		return nil, err
	}
	return g.Seal(nonce, nonce, []byte(text), []byte(id)), nil
}

func (a *App) unseal(id string, sealed []byte) string {
	if len(sealed) == 0 {
		return ""
	}
	g, err := a.chatAEAD()
	if err != nil || len(sealed) < g.NonceSize() {
		return ""
	}
	plain, err := g.Open(nil, sealed[:g.NonceSize()], sealed[g.NonceSize():], []byte(id))
	if err != nil {
		log.Printf("chat: message %s does not open: %v", id, err)
		return ""
	}
	return string(plain)
}

func canChat(role string) bool { return role != "viewer" }

// chatWith reads the conversation with a business, or makes it when the company may write to it (start). A
// conversation that does not exist and may not start is not found.
func (a *App) chatWith(c *gin.Context, start bool) (Chat, string, bool) {
	ctx, me, other := c.Request.Context(), tenant(c), c.Param("tid")
	if _, err := uuid.Parse(other); err != nil || other == me {
		fail(c, 404, "Conversation not found")
		return Chat{}, "", false
	}
	// A business blocked, or that blocked this one, gets no new message (annexmart.go).
	if start && a.blockedEither(ctx, me, other) {
		fail(c, 403, "You cannot message this business")
		return Chat{}, "", false
	}
	var ch Chat
	err := a.mart.Collection("chats").FindOne(ctx, bson.M{"_id": chatID(me, other)}).Decode(&ch)
	if err == nil {
		return ch, other, true
	}
	if !errors.Is(err, mongo.ErrNoDocuments) {
		dbError(c, err)
		return ch, "", false
	}
	see, err := a.canSee(ctx, me, other)
	if err != nil {
		dbError(c, err)
		return ch, "", false
	}
	cards, err := a.companyCards(ctx, []string{other})
	if err == nil && cards[other].ID == "" {
		see = false
	}
	if !see {
		fail(c, 404, "You can message a business whose profile you can see")
		return ch, "", false
	}
	if !start {
		return Chat{ID: chatID(me, other), Members: []string{me, other}}, other, true
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	ch = Chat{ID: chatID(me, other), Members: []string{me, other}, At: now, By: me, Created: now}
	if _, err = a.mart.Collection("chats").UpdateOne(ctx, bson.M{"_id": ch.ID}, bson.M{"$setOnInsert": ch}, options.UpdateOne().SetUpsert(true)); err != nil {
		dbError(c, err)
		return ch, "", false
	}
	return ch, other, true
}

// shownMessages fills messages for the reader: text opened, whose they are, the posts sent on and the replies quoted.
func (a *App) shownMessages(ctx context.Context, me string, msgs []ChatMessage) ([]ChatMessage, error) {
	postIDs, replyIDs := []string{}, []string{}
	for _, m := range msgs {
		if m.Post != "" {
			postIDs = append(postIDs, m.Post)
		}
		if m.Reply != "" {
			replyIDs = append(replyIDs, m.Reply)
		}
	}
	posts := map[string]Post{}
	if len(postIDs) > 0 {
		found, err := a.findPosts(ctx, bson.M{"_id": bson.M{"$in": postIDs}}, options.Find().SetProjection(bson.M{"hot": 0}))
		if err != nil {
			return nil, err
		}
		for _, p := range found {
			posts[p.ID] = p
		}
	}
	replies := map[string]ChatMessage{}
	if len(replyIDs) > 0 {
		var found []ChatMessage
		cur, err := a.mart.Collection("chat_messages").Find(ctx, bson.M{"_id": bson.M{"$in": replyIDs}})
		if err == nil {
			err = cur.All(ctx, &found)
		}
		if err != nil {
			return nil, err
		}
		for _, r := range found {
			replies[r.ID] = r
		}
	}
	var x *audience
	owners := []string{}
	for _, p := range posts {
		owners = append(owners, p.TenantID)
	}
	cards, err := a.companyCards(ctx, owners)
	if err != nil {
		return nil, err
	}
	for i := range msgs {
		m := &msgs[i]
		m.Mine = m.From == me
		if m.Unsent {
			m.Sealed, m.Media, m.Post, m.Reply = nil, nil, "", ""
			continue
		}
		m.Text = a.unseal(m.ID, m.Sealed)
		// A text that no longer opens (sealed under another server key) says so, instead of an empty bubble.
		if m.Text == "" && m.Kind == "text" && len(m.Sealed) > 0 {
			m.Text = "This message can no longer be read"
		}
		m.Photo = m.Media != nil && m.Kind != "file"
		if m.Post != "" {
			p, found := posts[m.Post]
			sp := &sharedPost{ID: m.Post, Gone: !found}
			if found {
				if x == nil {
					aud, err := a.audienceOf(ctx, me)
					if err != nil {
						return nil, err
					}
					x = &aud
				}
				card := cards[p.TenantID]
				sp.Kind, sp.TID, sp.Company, sp.Logo = p.Kind, p.TenantID, card.Name, card.Logo
				switch {
				case !x.sees(p.TenantID):
					sp.Unseen = true
				case p.Expires != nil && time.Now().After(*p.Expires):
					sp.Expired = true
				default:
					sp.Caption = p.Caption
					if utf8.RuneCountInString(sp.Caption) > 140 {
						sp.Caption = string([]rune(sp.Caption)[:140]) + "…"
					}
					if len(p.Media) > 0 {
						sp.Thumb, sp.Video = p.Media[0].Thumb != "", isVideo(p.Media[0].Type)
					}
				}
			}
			m.Shared = sp
		}
		if r, found := replies[m.Reply]; found && r.Chat == m.Chat {
			text := "Message unsent"
			if !r.Unsent {
				text = cmp.Or(a.unseal(r.ID, r.Sealed), map[string]string{"photo": "Photo", "post": "Post"}[r.Kind])
			}
			if utf8.RuneCountInString(text) > 120 {
				text = string([]rune(text)[:120]) + "…"
			}
			m.Replying = &replyCard{ID: r.ID, Mine: r.From == me, Text: text}
		}
		m.Sealed = nil
	}
	return msgs, nil
}

// chatSummary is a conversation in the list.
type chatSummary struct {
	With   businessCard `json:"with"`
	Last   *ChatMessage `json:"last,omitempty"`
	At     time.Time    `json:"at"`
	Unread int64        `json:"unread"`
}

// unreadIn counts the other business's messages after me's read mark.
func (a *App) unreadIn(ctx context.Context, ch Chat, me string) (int64, error) {
	filter := bson.M{"cid": ch.ID, "from": bson.M{"$ne": me}, "del": bson.M{"$ne": true}}
	if at, read := ch.Read[me]; read {
		filter["at"] = bson.M{"$gt": at}
	}
	return a.mart.Collection("chat_messages").CountDocuments(ctx, filter, options.Count().SetLimit(99))
}

// listChats: GET /chat, the company's conversations, latest first, each with its last message and unread count.
func (a *App) listChats(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	var chats []Chat
	cur, err := a.mart.Collection("chats").Find(ctx, bson.M{"m": me, "last": bson.M{"$gt": ""}}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(maxChats))
	if err == nil {
		err = cur.All(ctx, &chats)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	others, lastIDs := []string{}, []string{}
	for _, ch := range chats {
		others = append(others, otherOf(ch, me))
		lastIDs = append(lastIDs, ch.Last)
	}
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	cards, err := a.companyCards(ctx, others)
	if err != nil {
		dbError(c, err)
		return
	}
	var lasts []ChatMessage
	if cur, err = a.mart.Collection("chat_messages").Find(ctx, bson.M{"_id": bson.M{"$in": lastIDs}}); err == nil {
		err = cur.All(ctx, &lasts)
	}
	if err == nil {
		lasts, err = a.shownMessages(ctx, me, lasts)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	byID := map[string]ChatMessage{}
	for _, m := range lasts {
		byID[m.ID] = m
	}
	out := []chatSummary{}
	for _, ch := range chats {
		other := otherOf(ch, me)
		card := cmp.Or(cards[other], companyCard{ID: other, Name: "A business"})
		s := chatSummary{With: businessCard{companyCard: card, relation: x.relation(other)}, At: ch.At}
		if m, found := byID[ch.Last]; found {
			s.Last = &m
		}
		if s.Unread, err = a.unreadIn(ctx, ch, me); err != nil {
			dbError(c, err)
			return
		}
		out = append(out, s)
	}
	ok(c, 200, "Messages", out)
}

func otherOf(ch Chat, me string) string {
	for _, m := range ch.Members {
		if m != me {
			return m
		}
	}
	return me
}

// unreadChats: GET /chat/unread, how many conversations have messages the company has not read.
func (a *App) unreadChats(c *gin.Context) {
	ctx, me := c.Request.Context(), tenant(c)
	var chats []Chat
	cur, err := a.mart.Collection("chats").Find(ctx, bson.M{"m": me, "last": bson.M{"$gt": ""}, "$expr": bson.M{"$gt": bson.A{"$at", bson.M{"$ifNull": bson.A{"$read." + me, time.Time{}}}}}},
		options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(100))
	if err == nil {
		err = cur.All(ctx, &chats)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	n := 0
	for _, ch := range chats {
		if u, err := a.unreadIn(ctx, ch, me); err == nil && u > 0 {
			n++
		}
	}
	ok(c, 200, "Unread", gin.H{"chats": n})
}

// chatMessages: GET /chat/with/:tid?before=, the conversation's messages, a page at a time, oldest first on the page.
func (a *App) chatMessages(c *gin.Context) {
	ch, other, found := a.chatWith(c, false)
	if !found {
		return
	}
	ctx, me := c.Request.Context(), tenant(c)
	filter := bson.M{"cid": ch.ID}
	if before, e := time.Parse(time.RFC3339Nano, c.Query("before")); e == nil {
		filter["at"] = bson.M{"$lt": before}
	}
	var msgs []ChatMessage
	cur, err := a.mart.Collection("chat_messages").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetLimit(pageOfMessages+1))
	if err == nil {
		err = cur.All(ctx, &msgs)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	next := ""
	if len(msgs) > pageOfMessages {
		msgs = msgs[:pageOfMessages]
		next = msgs[len(msgs)-1].At.Format(time.RFC3339Nano)
	}
	slices.Reverse(msgs)
	if msgs, err = a.shownMessages(ctx, me, msgs); err != nil {
		dbError(c, err)
		return
	}
	x, err := a.audienceOf(ctx, me)
	if err != nil {
		dbError(c, err)
		return
	}
	cards, err := a.companyCards(ctx, []string{other})
	if err != nil {
		dbError(c, err)
		return
	}
	card := cmp.Or(cards[other], companyCard{ID: other, Name: "A business"})
	var seen *time.Time
	if at, read := ch.Read[other]; read {
		seen = &at
	}
	ok(c, 200, card.Name, gin.H{"with": businessCard{companyCard: card, relation: x.relation(other)}, "messages": msgs, "next": next, "seenAt": seen,
		"canWrite": canChat(actor(c).Role), "reactions": chatReactions})
}

// newMessage stores a message in a conversation, moves the conversation on, and sends chat.message.
func (a *App) newMessage(c *gin.Context, ch Chat, other string, m ChatMessage) bool {
	ctx := c.Request.Context()
	first := ch.Last == ""
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.mart.Collection("chat_messages").InsertOne(ctx, m); e != nil {
			return e
		}
		_, e := a.mart.Collection("chats").UpdateOne(ctx, bson.M{"_id": ch.ID}, bson.M{"$set": bson.M{"last": m.ID, "at": m.At, "read." + m.From: m.At}})
		return e
	})
	if err != nil {
		dbError(c, err)
		return false
	}
	a.emit(topicChat, Event{Type: "chat.message", TID: m.From, UID: m.By, ID: m.ID, To: other, Chat: ch.ID, Kind: m.Kind, First: first})
	if m.Post != "" {
		var p Post
		if a.mart.Collection("posts").FindOne(ctx, bson.M{"_id": m.Post}, options.FindOne().SetProjection(bson.M{"tid": 1, "kind": 1, "tags": 1})).Decode(&p) == nil && p.Kind == "reel" && p.TenantID != m.From {
			a.emit(topicReels, Event{Type: "reel.shared", EventID: uuid.NewString(), TID: p.TenantID, ID: p.ID, Tags: p.Tags, ViewerTID: m.From, ViewerUID: m.By})
		}
	}
	return true
}

// sendMessage: POST /chat/with/:tid {text, replyTo, post}: text (emoji are text), a post or reel sent on, or both.
func (a *App) sendMessage(c *gin.Context) {
	if !canChat(actor(c).Role) {
		fail(c, 403, "Your role does not allow this action")
		return
	}
	var in struct {
		Text  string `json:"text"`
		Reply string `json:"replyTo"`
		Post  string `json:"post"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid message", err)
		return
	}
	in.Text = strings.TrimSpace(in.Text)
	if in.Text == "" && in.Post == "" {
		fail(c, 400, "Write a message")
		return
	}
	if utf8.RuneCountInString(in.Text) > maxChatText {
		fail(c, 400, "A message is at most 4,000 characters")
		return
	}
	ch, other, found := a.chatWith(c, true)
	if !found {
		return
	}
	ctx, me, u := c.Request.Context(), tenant(c), actor(c)
	m := ChatMessage{ID: uuid.NewString(), Chat: ch.ID, From: me, By: u.ID, ByName: u.Name, Kind: "text", At: time.Now().UTC().Truncate(time.Millisecond)}
	if in.Post != "" {
		var p Post
		if err := a.mart.Collection("posts").FindOne(ctx, bson.M{"_id": in.Post}).Decode(&p); err != nil {
			fail(c, 404, "Post not found")
			return
		}
		if see, err := a.canSee(ctx, me, p.TenantID); err != nil || !see {
			fail(c, 404, "Post not found")
			return
		}
		m.Kind, m.Post = "post", p.ID
	}
	if !a.replyOK(c, ch, in.Reply) {
		return
	}
	m.Reply = in.Reply
	var err error
	if m.Sealed, err = a.seal(m.ID, in.Text); err != nil {
		log.Printf("chat: sealing failed: %v", err)
		fail(c, 500, "The message could not be sent")
		return
	}
	if !a.newMessage(c, ch, other, m) {
		return
	}
	out, err := a.shownMessages(ctx, me, []ChatMessage{m})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 201, "Sent", out[0])
}

// replyOK checks a quoted message is of the same conversation.
func (a *App) replyOK(c *gin.Context, ch Chat, id string) bool {
	if id == "" {
		return true
	}
	n, err := a.mart.Collection("chat_messages").CountDocuments(c.Request.Context(), bson.M{"_id": id, "cid": ch.ID})
	if err != nil {
		dbError(c, err)
		return false
	}
	if n == 0 {
		fail(c, 400, "The message replied to is not in this conversation")
		return false
	}
	return true
}

// sendPhoto: POST /chat/with/:tid/photo, a form with file (a photo, shrunk by the app), thumb (its small copy), text
// (a caption) and replyTo.
func (a *App) sendPhoto(c *gin.Context) {
	if !canChat(actor(c).Role) {
		fail(c, 403, "Your role does not allow this action")
		return
	}
	header, err := c.FormFile("file")
	if err != nil {
		fail(c, 400, "Choose a photo")
		return
	}
	text := strings.TrimSpace(c.PostForm("text"))
	if utf8.RuneCountInString(text) > maxChatText {
		fail(c, 400, "A message is at most 4,000 characters")
		return
	}
	ch, other, found := a.chatWith(c, true)
	if !found || !a.replyOK(c, ch, c.PostForm("replyTo")) {
		return
	}
	me, u, now := tenant(c), actor(c), time.Now().UTC().Truncate(time.Millisecond)
	m := ChatMessage{ID: uuid.NewString(), Chat: ch.ID, From: me, By: u.ID, ByName: u.Name, Kind: "photo", At: now, Reply: c.PostForm("replyTo")}
	media, problem, err := a.storeMedia(header, func(ext string) string { return uploadRel(me, "chat", m.ID, ext, now) }, false, true)
	if problem != "" || err != nil {
		if problem != "" {
			fail(c, 400, problem)
		} else {
			log.Printf("chat: storing a photo failed: %v", err)
			fail(c, 500, "The photo could not be sent")
		}
		return
	}
	if thumb, e := c.FormFile("thumb"); e == nil && thumb.Size <= maxThumbBytes {
		if small, problem, e := a.storeMedia(thumb, func(ext string) string { return uploadRel(me, "chat", m.ID+".thumb", ext, now) }, false, true); e == nil && problem == "" {
			media.Thumb, media.ThumbType = small.Path, small.Type
		}
	}
	m.Media = &media
	if m.Sealed, err = a.seal(m.ID, text); err != nil {
		log.Printf("chat: sealing failed: %v", err)
		fail(c, 500, "The message could not be sent")
		return
	}
	if !a.newMessage(c, ch, other, m) {
		a.dropChatFiles(m)
		return
	}
	out, err := a.shownMessages(c.Request.Context(), me, []ChatMessage{m})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 201, "Sent", out[0])
}

func (a *App) dropChatFiles(m ChatMessage) {
	if m.Media == nil {
		return
	}
	for _, f := range []string{m.Media.Path, m.Media.Thumb} {
		if f != "" && validUpload(m.From, f) {
			if err := os.Remove(a.uploadPath(f)); err != nil && !errors.Is(err, os.ErrNotExist) {
				log.Printf("chat: removing %s failed: %v", f, err)
			}
		}
	}
}

// readChat: POST /chat/with/:tid/read, the company has read the conversation up to now. With nothing unread it
// changes nothing and sends no event, so the pages that reload on a read do not read again in a loop.
func (a *App) readChat(c *gin.Context) {
	ch, other, found := a.chatWith(c, false)
	if !found {
		return
	}
	me := tenant(c)
	if ch.Last == "" {
		c.Status(204)
		return
	}
	if n, err := a.unreadIn(c.Request.Context(), ch, me); err != nil || n == 0 {
		if err != nil {
			dbError(c, err)
		} else {
			c.Status(204)
		}
		return
	}
	if _, err := a.mart.Collection("chats").UpdateOne(c.Request.Context(), bson.M{"_id": ch.ID}, bson.M{"$max": bson.M{"read." + me: time.Now().UTC().Truncate(time.Millisecond)}}); err != nil {
		dbError(c, err)
		return
	}
	a.emit(topicChat, Event{Type: "chat.read", TID: me, To: other, Chat: ch.ID})
	c.Status(204)
}

// ownChatMessage reads a message of a conversation the company is in.
func (a *App) chatMessage(c *gin.Context) (ChatMessage, string, bool) {
	var m ChatMessage
	ctx, me := c.Request.Context(), tenant(c)
	err := a.mart.Collection("chat_messages").FindOne(ctx, bson.M{"_id": c.Param("id")}).Decode(&m)
	if err == nil && !strings.Contains("|"+m.Chat+"|", "|"+me+"|") {
		err = mongo.ErrNoDocuments
	}
	if err != nil {
		if errors.Is(err, mongo.ErrNoDocuments) {
			fail(c, 404, "Message not found")
		} else {
			dbError(c, err)
		}
		return m, "", false
	}
	a1, b1, _ := strings.Cut(m.Chat, "|")
	other := a1
	if other == me {
		other = b1
	}
	return m, other, true
}

// reactMessage: POST /chat/messages/:id/react {emoji}; blank takes the company's reaction off.
func (a *App) reactMessage(c *gin.Context) {
	if !canChat(actor(c).Role) {
		fail(c, 403, "Your role does not allow this action")
		return
	}
	var in struct {
		Emoji string `json:"emoji"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || (in.Emoji != "" && !slices.Contains(chatReactions, in.Emoji)) {
		fail(c, 400, "React with one of the offered emoji")
		return
	}
	m, other, found := a.chatMessage(c)
	if !found {
		return
	}
	if m.Unsent {
		fail(c, 400, "This message was unsent")
		return
	}
	me := tenant(c)
	update := bson.M{"$set": bson.M{"react." + me: in.Emoji}}
	if in.Emoji == "" {
		update = bson.M{"$unset": bson.M{"react." + me: ""}}
	}
	if _, err := a.mart.Collection("chat_messages").UpdateOne(c.Request.Context(), bson.M{"_id": m.ID}, update); err != nil {
		dbError(c, err)
		return
	}
	a.emit(topicChat, Event{Type: "chat.reacted", TID: me, To: other, Chat: m.Chat, ID: m.ID})
	c.Status(204)
}

// unsendMessage: DELETE /chat/messages/:id, the company's own message gone for both; its photo is removed.
func (a *App) unsendMessage(c *gin.Context) {
	if !canChat(actor(c).Role) {
		fail(c, 403, "Your role does not allow this action")
		return
	}
	m, other, found := a.chatMessage(c)
	if !found {
		return
	}
	if m.From != tenant(c) {
		fail(c, 403, "Only your own messages can be unsent")
		return
	}
	if _, err := a.mart.Collection("chat_messages").UpdateOne(c.Request.Context(), bson.M{"_id": m.ID}, bson.M{"$set": bson.M{"del": true}, "$unset": bson.M{"enc": "", "media": "", "post": "", "react": ""}}); err != nil {
		dbError(c, err)
		return
	}
	a.dropChatFiles(m)
	_ = a.auditChange(c.Request.Context(), c, "unsent message", "chat", m.ID, fmt.Sprintf("%s message", m.Kind), nil, nil)
	a.emit(topicChat, Event{Type: "chat.unsent", TID: m.From, To: other, Chat: m.Chat, ID: m.ID})
	ok(c, 200, "Unsent", nil)
}

// chatMedia: GET /chat/messages/:id/media?size=thumb, a photo of a conversation the company is in.
func (a *App) chatMedia(c *gin.Context) {
	m, _, found := a.chatMessage(c)
	if !found {
		return
	}
	if m.Media == nil || m.Unsent {
		fail(c, 404, "Not found")
		return
	}
	file, kind := m.Media.Path, m.Media.Type
	if c.Query("size") == "thumb" && m.Media.Thumb != "" {
		file, kind = m.Media.Thumb, m.Media.ThumbType
	}
	if !validUpload(m.From, file) {
		fail(c, 404, "Not found")
		return
	}
	f, err := a.openUpload(file)
	if err != nil {
		fail(c, 404, "The file is missing from storage")
		return
	}
	defer f.Close()
	if m.Kind == "file" {
		serveChatFile(c, m, f)
		return
	}
	c.Header("Content-Type", kind)
	c.Header("Cache-Control", "private, max-age=86400")
	http.ServeContent(c.Writer, c.Request, "", m.At, f)
}

// chatEvent handles chat.message, chat.read, chat.reacted and chat.unsent: both companies' open pages reload the
// conversation. A message also rings the other business's bell, at most once an hour a conversation, so a long
// exchange does not flood it.
func (a *App) chatEvent(ctx context.Context, e Event) error {
	a.changed(e.TID, "chat", "")
	a.changed(e.To, "chat", "")
	if e.Type != "chat.message" {
		return nil
	}
	key := "annexprime:" + a.cfg.Database + ":chat-notice:" + e.Chat + ":" + e.To
	fresh, err := a.redis.SetNX(ctx, key, "1", time.Hour).Result()
	if err != nil || !fresh {
		return nil
	}
	cards, err := a.companyCards(ctx, []string{e.TID})
	if err != nil {
		return err
	}
	from := cmp.Or(cards[e.TID].Name, "A business")
	text := from + " sent you a message"
	if e.First {
		text = from + " started a conversation with you"
	}
	a.notice(ctx, e.To, Notice{Kind: noticeMessage, Text: text, Link: "/chat/"+e.TID, From: from}, false)
	return nil
}
