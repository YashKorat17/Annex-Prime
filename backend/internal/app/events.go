package app

import (
	"context"
	"log"
	"time"
)

// Events: what happens in the app that other parts react to once the request has answered. A post or story
// published or deleted reaches the pages of every business in the publisher's network (posts.go); a story seen
// is counted for its owner; a reel watched or sent on ranks it and teaches the viewer's taste (reels.go); a follow
// tells the business followed (follows.go); a message, read, reaction or unsend reaches both businesses' pages
// (chat.go); an invoice, payment or purchase order sent through the Annex Ecosystem tells the company it reached
// (aes.go); every device signed out at once emails the person (devices.go).
//
// Events run asynchronously on a bounded pool of in-process background workers so requests answer right away.

const eventWorkers = 16

// Event is one thing that happened. Type says what; the other fields are what its handler needs.
type Event struct {
	Type    string    `json:"type"`
	EventID string    `json:"eid,omitempty"` // events counted once each (reel.watched, reel.shared) carry their own ID
	At      time.Time `json:"at"`
	TID     string    `json:"tid,omitempty"` // the company it happened in (a post's owner, a follower, a sender)
	UID     string    `json:"uid,omitempty"` // the person who did it
	ID      string    `json:"id,omitempty"`  // the post, the business followed, the message or the record
	Kind    string    `json:"kind,omitempty"`
	Tags    []string  `json:"tags,omitempty"`
	// story.seen, reel.watched and reel.shared: who saw it; how long a reel was watched, of how long, and whether whole.
	ViewerTID string  `json:"vtid,omitempty"`
	ViewerUID string  `json:"vuid,omitempty"`
	Seconds   float64 `json:"s,omitempty"`
	Length    float64 `json:"len,omitempty"`
	Whole     bool    `json:"whole,omitempty"`
	// chat.*: the other business and the conversation; First: the conversation's first message. Text never travels.
	To    string `json:"to,omitempty"`
	Chat  string `json:"cid,omitempty"`
	First bool   `json:"first,omitempty"`
	// aes.shared: the record's number, the company it reached before (Was), and whether it was deleted.
	Code    string `json:"code,omitempty"`
	Was     string `json:"was,omitempty"`
	Deleted bool   `json:"del,omitempty"`
	// devices.signed-out: where to tell the person, and what happened.
	Email  string `json:"email,omitempty"`
	Name   string `json:"name,omitempty"`
	Device string `json:"device,omitempty"`
	IP     string `json:"ip,omitempty"`
	Count  int    `json:"count,omitempty"`
	Kept   bool   `json:"kept,omitempty"`
}

// startEventWorkers launches the worker pool that processes queued events in the background.
func (a *App) startEventWorkers() {
	for range eventWorkers {
		a.eventWG.Add(1)
		go func() {
			defer a.eventWG.Done()
			safely("event worker", a.eventWorker)
		}()
	}
}

func (a *App) eventWorker() {
	for {
		select {
		case <-a.quit:
			return
		case e := <-a.eventQ:
			a.handleEvent(e)
		}
	}
}

// emit queues an event for asynchronous handling in the background worker pool, falling back to a spawned job if full.
func (a *App) emit(e Event) {
	if e.At.IsZero() {
		e.At = time.Now().UTC()
	}
	select {
	case a.eventQ <- e:
	default:
		a.spawn("event "+e.Type, func() { a.handleEvent(e) })
	}
}

// handleEvent runs an event's handler in the background.
func (a *App) handleEvent(e Event) {
	ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
	defer cancel()
	var err error
	switch e.Type {
	case "post.published", "post.deleted":
		err = a.postChanged(ctx, e)
	case "story.seen":
		err = a.storySeen(ctx, e)
	case "reel.watched", "reel.shared":
		err = a.reelWatched(ctx, e)
	case "follow.created", "follow.removed":
		err = a.followChanged(ctx, e)
	case "chat.message", "chat.read", "chat.reacted", "chat.unsent":
		err = a.chatEvent(ctx, e)
	case "aes.shared":
		a.shareNotice(e.Was, Record{ID: e.ID, TenantID: e.TID, Kind: e.Kind, Code: e.Code, AESTo: e.To, IsDelete: e.Deleted})
	case "aes.delivered":
		a.sentNotice(ctx, e.To, int64(e.Count))
	case "aes.withdrawn":
		a.takenNotice(e.TID, e.To, int64(e.Count))
	case "devices.signed-out":
		err = a.tellSignedOut(e)
	default:
		log.Printf("events: no handler for %q", e.Type)
	}
	if err != nil {
		log.Printf("event %s of %s failed: %v", e.Type, e.TID, err)
	}
}
