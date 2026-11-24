package app

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"strings"
	"time"

	"github.com/twmb/franz-go/pkg/kadm"
	"github.com/twmb/franz-go/pkg/kerr"
	"github.com/twmb/franz-go/pkg/kgo"
	"github.com/twmb/franz-go/pkg/sasl/plain"
)

// Events: what happens in the app that other parts react to once the request has answered. A post or story
// published or deleted reaches the pages of every business in the publisher's network (posts.go); a story seen
// is counted for its owner; a reel watched or sent on ranks it and teaches the viewer's taste (reels.go); a follow
// tells the business followed (follows.go); a message, read, reaction or unsend reaches both businesses' pages
// (chat.go); an invoice, payment or purchase order sent through the Annex Ecosystem tells the company it reached
// (aes.go); every device signed out at once emails the person (devices.go).
//
// With USE_KAFKA=yes (compose.production.yaml sets it) they go through Apache Kafka (KAFKA_BROKERS, signed in with KAFKA_USER and
// KAFKA_PASSWORD): the request only appends the event to its topic, and this API's consumer group handles it,
// so a slow fan-out or email never holds a request up, and an event waits in Kafka while the API restarts.
// Without Kafka (development, or Kafka down when the event is sent) the same handler runs in this process
// right after the request.

// Topics, one a kind of event. Each keeps a week of events; a company's events share a key, so they stay in order.
const (
	topicPosts    = "annexprime.posts"
	topicReels    = "annexprime.reels"
	topicSocial   = "annexprime.social"
	topicChat     = "annexprime.chat"
	topicAES      = "annexprime.aes"
	topicSecurity = "annexprime.security"
)

var eventTopics = []string{topicPosts, topicReels, topicSocial, topicChat, topicAES, topicSecurity}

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

// kafkaBus holds the producer and the consumer group's client; nil when Kafka is off.
type kafkaBus struct {
	producer *kgo.Client
	consumer *kgo.Client
	stop     context.CancelFunc
	group    string
}

func (k *kafkaBus) options(cfg Config) []kgo.Opt {
	opts := []kgo.Opt{kgo.SeedBrokers(cfg.KafkaBrokers...), kgo.ClientID("annexprime"), kgo.DialTimeout(5 * time.Second)}
	if cfg.KafkaUser != "" {
		opts = append(opts, kgo.SASL(plain.Auth{User: cfg.KafkaUser, Pass: cfg.KafkaPassword}.AsMechanism()))
	}
	return opts
}

// startKafka connects the producer and the consumer group. It does not wait for Kafka: a broker that is not up
// yet is dialled again by the clients, and the topics are made as soon as it answers.
func (a *App) startKafka() error {
	if !a.cfg.Kafka {
		return nil
	}
	k := &kafkaBus{group: "annexprime-" + a.cfg.Database}
	var err error
	// A record that cannot reach Kafka in 15 seconds is handled here instead (emit), so nothing waits long on it.
	if k.producer, err = kgo.NewClient(append(k.options(a.cfg), kgo.RecordDeliveryTimeout(15*time.Second), kgo.ProducerLinger(5*time.Millisecond))...); err != nil {
		return fmt.Errorf("kafka producer: %w", err)
	}
	// Offsets are committed only for events handled (MarkCommitRecords), so one the API stopped during is handled
	// again after the restart; every handler may run twice without harm.
	k.consumer, err = kgo.NewClient(append(k.options(a.cfg), kgo.ConsumerGroup(k.group), kgo.ConsumeTopics(eventTopics...),
		kgo.AutoCommitMarks(), kgo.ConsumeResetOffset(kgo.NewOffset().AtStart()), kgo.FetchMaxWait(2*time.Second))...)
	if err != nil {
		k.producer.Close()
		return fmt.Errorf("kafka consumer: %w", err)
	}
	ctx, stop := context.WithCancel(context.Background())
	k.stop = stop
	a.kafka = k
	go safely("kafka topics", func() { a.makeTopics(ctx) })
	go safely("kafka events", func() { a.consumeEvents(ctx) })
	return nil
}

// makeTopics creates the event topics once Kafka answers; ones already there are left as they are.
func (a *App) makeTopics(ctx context.Context) {
	admin := kadm.NewClient(a.kafka.producer)
	for wait := time.Second; ; wait = min(wait*2, time.Minute) {
		call, cancel := context.WithTimeout(ctx, 10*time.Second)
		week := "604800000"
		res, err := admin.CreateTopics(call, 3, 1, map[string]*string{"retention.ms": &week}, eventTopics...)
		cancel()
		if err == nil {
			for _, t := range res.Sorted() {
				if t.Err != nil && !errors.Is(t.Err, kerr.TopicAlreadyExists) {
					err = t.Err
				}
			}
		}
		if err == nil {
			log.Printf("kafka: topics %s ready", strings.Join(eventTopics, ", "))
			return
		}
		log.Printf("kafka: making the topics failed (trying again in %s): %v", wait, err)
		select {
		case <-ctx.Done():
			return
		case <-time.After(wait):
		}
	}
}

// consumeEvents handles each event of the group's share of the topics, until the API stops.
func (a *App) consumeEvents(ctx context.Context) {
	cl := a.kafka.consumer
	for {
		fetches := cl.PollFetches(ctx)
		if fetches.IsClientClosed() || ctx.Err() != nil {
			return
		}
		fetches.EachError(func(topic string, _ int32, err error) {
			if !errors.Is(err, context.Canceled) {
				log.Printf("kafka: reading %s: %v", topic, err)
			}
		})
		// Pause briefly after errors only (EachError), so a broker that is down is not dialled in a tight loop.
		if len(fetches.Errors()) > 0 && fetches.NumRecords() == 0 {
			select {
			case <-ctx.Done():
				return
			case <-time.After(2 * time.Second):
			}
		}
		fetches.EachRecord(func(r *kgo.Record) {
			var e Event
			if err := json.Unmarshal(r.Value, &e); err != nil {
				log.Printf("kafka: an unreadable event on %s at %d skipped: %v", r.Topic, r.Offset, err)
			} else {
				safely("event "+e.Type, func() { a.handleEvent(e) })
			}
			cl.MarkCommitRecords(r)
		})
	}
}

// emit sends an event: to Kafka when it is on, else to its handler in this process. A record Kafka refuses or
// cannot take in time is handled here too, so the event is never lost to an outage.
func (a *App) emit(topic string, e Event) {
	if e.At.IsZero() {
		e.At = time.Now().UTC()
	}
	if a.kafka == nil {
		a.spawn("event "+e.Type, func() { a.handleEvent(e) })
		return
	}
	value, err := json.Marshal(e)
	if err != nil {
		log.Printf("kafka: event %s not sent: %v", e.Type, err)
		return
	}
	key := e.TID
	if key == "" {
		key = e.UID
	}
	a.jobs.Add(1)
	a.kafka.producer.Produce(context.Background(), &kgo.Record{Topic: topic, Key: []byte(key), Value: value}, func(_ *kgo.Record, err error) {
		defer a.jobs.Done()
		if err != nil {
			log.Printf("kafka: event %s handled here instead: %v", e.Type, err)
			go safely("event "+e.Type, func() { a.handleEvent(e) })
		}
	})
}

// handleEvent runs an event's handler; each may run more than once for one event (Kafka delivers at least once).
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

// closeKafka sends what the producer still holds and leaves the consumer group, committing what was handled.
func (a *App) closeKafka() {
	if a.kafka == nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	_ = a.kafka.producer.Flush(ctx)
	a.kafka.stop()
	a.kafka.consumer.Close()
	a.kafka.producer.Close()
}

// kafkaStatus is Kafka's line on the status page.
func (a *App) kafkaStatus(ctx context.Context) serviceStatus {
	if a.kafka == nil {
		return serviceStatus{Name: "Kafka", State: "off", Detail: "Not used (USE_KAFKA off): events are handled inside the API"}
	}
	return timed("Kafka", func() (string, error) {
		ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
		defer cancel()
		if err := a.kafka.producer.Ping(ctx); err != nil {
			return "", fmt.Errorf("%v (events are handled inside the API meanwhile)", err)
		}
		return "Events: " + strings.Join(eventTopics, ", ") + " · group " + a.kafka.group, nil
	})
}
