package app

import (
	"context"
	"log"
	"slices"
	"strings"
	"time"

	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Phone keys. When a business joins AnnexOne (or names its number), the customers other businesses keep with its phone
// number are found: they get its username (linkAnnexUserByPhone) and their bills reach it (claimInvoices). Phones are kept
// as typed ("+91 98200 41523"), so that search was a regular expression over every company's customers and products, which
// no index serves: with 40,000 companies it read some 27 million documents and outlasted the request.
//
// Now each record stores the last ten digits of each phone (phk), written with it (MarshalBSON), and an index on phk finds
// them at once. Records saved before have theirs filled in once at start-up (fillPhoneKeys); until that is done the old
// search runs.

// phoneKeys are the search keys of a record's phones: each one's last ten digits, numbers of fewer than seven left out.
func phoneKeys(phones []string) []string {
	var keys []string
	for _, p := range phones {
		if k := phoneKey(p); len(k) >= 7 && !slices.Contains(keys, k) {
			keys = append(keys, k)
		}
	}
	return keys
}

// MarshalBSON writes a record with its phone keys, however it is saved (insert, replace or a whole-record $set).
func (r Record) MarshalBSON() ([]byte, error) {
	type stored Record // without this method, so marshaling it does not come back here
	s := stored(r)
	s.PhoneKeys = phoneKeys(r.Phones)
	return bson.Marshal(s)
}

// phoneKeysMeta marks in meta that every record saved before phone keys has its own.
const phoneKeysMeta = "phone-keys-v1"

// phoneMatch is the filter for records holding a phone whose last digits are these: by the phk index once every record has
// its keys, by the old expression until then.
func (a *App) phoneMatch(ctx context.Context, last10 string) bson.M {
	if a.phoneKeysReady.Load() {
		return bson.M{"phk": last10}
	}
	if n, err := a.db.Collection("meta").CountDocuments(ctx, bson.M{"_id": phoneKeysMeta}); err == nil && n > 0 {
		a.phoneKeysReady.Store(true)
		return bson.M{"phk": last10}
	}
	return bson.M{"phones": bson.M{"$regex": strings.Join(strings.Split(last10, ""), `[^0-9]*`) + "$"}}
}

// fillPhoneKeys gives the customers and products saved before phone keys theirs, a thousand at a time, once.
func (a *App) fillPhoneKeys() {
	ctx, cancel := context.WithTimeout(context.Background(), 6*time.Hour)
	defer cancel()
	if n, err := a.db.Collection("meta").CountDocuments(ctx, bson.M{"_id": phoneKeysMeta}); err != nil || n > 0 {
		a.phoneKeysReady.Store(err == nil)
		return
	}
	total := 0
	for _, kind := range []string{"customers", "products"} {
		cur, err := a.col(kind).Find(ctx, bson.M{"phones.0": bson.M{"$exists": true}, "phk": bson.M{"$exists": false}}, options.Find().SetProjection(bson.M{"phones": 1}).SetBatchSize(1000))
		if err != nil {
			log.Printf("phone keys: reading %s failed: %v", kind, err)
			return
		}
		batch := []mongo.WriteModel{}
		flush := func() bool {
			if len(batch) == 0 {
				return true
			}
			if _, err := a.col(kind).BulkWrite(ctx, batch, options.BulkWrite().SetOrdered(false)); err != nil {
				log.Printf("phone keys: writing %s failed: %v", kind, err)
				return false
			}
			total += len(batch)
			batch = batch[:0]
			return true
		}
		for cur.Next(ctx) {
			var r struct {
				ID     string   `bson:"_id"`
				Phones []string `bson:"phones"`
			}
			if cur.Decode(&r) != nil {
				continue
			}
			keys := phoneKeys(r.Phones)
			if len(keys) == 0 {
				keys = []string{} // stored empty, so the next pass does not read it again
			}
			batch = append(batch, mongo.NewUpdateOneModel().SetFilter(bson.M{"_id": r.ID}).SetUpdate(bson.M{"$set": bson.M{"phk": keys}}))
			if len(batch) == 1000 && !flush() {
				cur.Close(ctx)
				return
			}
		}
		err = cur.Err()
		cur.Close(ctx)
		if err != nil || !flush() {
			log.Printf("phone keys: reading %s failed: %v", kind, err)
			return
		}
	}
	if _, err := a.db.Collection("meta").UpdateOne(ctx, bson.M{"_id": phoneKeysMeta}, bson.M{"$set": bson.M{"at": time.Now().UTC(), "n": total}}, options.UpdateOne().SetUpsert(true)); err != nil {
		log.Printf("phone keys: %v", err)
		return
	}
	a.phoneKeysReady.Store(true)
	if total > 0 {
		log.Printf("phone keys: %d records given theirs", total)
	}
}
