// Migrate all databases, collections, indexes and documents from MongoDB to ScyllaDB (docdb)
// and verify 100% count and document-by-document parity.
package main

import (
	"bytes"
	"context"
	"flag"
	"fmt"
	"log"
	"os"
	"reflect"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"annexprime/backend/internal/docdb"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/sync/errgroup"
)

func main() {
	mongoURI := flag.String("mongo", os.Getenv("MONGODB_URI"), "MongoDB connection URI")
	scyllaHosts := flag.String("scylla", "127.0.0.1", "ScyllaDB hosts (comma-separated)")
	scyllaPort := flag.Int("port", 9042, "ScyllaDB CQL port")
	scyllaRF := flag.Int("rf", 1, "ScyllaDB replication factor")
	dbsFlag := flag.String("dbs", "annexprime,annexmart,annexfiles,statistics", "Databases/keyspaces to migrate")
	verifyOnly := flag.Bool("verify-only", false, "Only verify parity without writing")
	flag.Parse()

	if *mongoURI == "" {
		log.Fatal("pass -mongo or set MONGODB_URI")
	}
	dbs := strings.Split(*dbsFlag, ",")
	for i := range dbs {
		dbs[i] = strings.TrimSpace(dbs[i])
	}

	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Minute)
	defer cancel()

	mc, err := mongo.Connect(options.Client().ApplyURI(*mongoURI))
	if err != nil {
		log.Fatalf("mongo connect: %v", err)
	}
	defer mc.Disconnect(context.Background())
	if err := mc.Ping(ctx, nil); err != nil {
		log.Fatalf("mongo ping: %v", err)
	}

	sc, err := docdb.Connect(ctx, docdb.Config{
		Hosts:             strings.Split(*scyllaHosts, ","),
		Port:              *scyllaPort,
		DefaultKeyspace:   dbs[0],
		ReplicationFactor: *scyllaRF,
		Keyspaces:         dbs,
	})
	if err != nil {
		log.Fatalf("scylla connect: %v", err)
	}
	defer sc.Disconnect(context.Background())

	var totalDocs, totalVerified atomic.Int64
	for _, dbName := range dbs {
		if dbName == "" {
			continue
		}
		mdb := mc.Database(dbName)
		sdb := sc.Database(dbName)
		colls, err := mdb.ListCollectionNames(ctx, bson.M{})
		if err != nil {
			log.Fatalf("list collections in %s: %v", dbName, err)
		}
		slices.Sort(colls)
		for _, colName := range colls {
			if strings.HasPrefix(colName, "system.") {
				continue
			}
			mcol := mdb.Collection(colName)
			scol := sdb.Collection(colName)

			if !*verifyOnly {
				// 1. Copy indexes first so inserts populate x_<col> and u_<col>.
				idxCur, err := mcol.Indexes().List(ctx)
				if err != nil {
					log.Fatalf("%s.%s list indexes: %v", dbName, colName, err)
				}
				var idxSpecs []bson.D
				if err := idxCur.All(ctx, &idxSpecs); err != nil {
					log.Fatalf("%s.%s decode indexes: %v", dbName, colName, err)
				}
				var models []mongo.IndexModel
				for _, spec := range idxSpecs {
					name := ""
					var keys bson.D
					var unique bool
					var partial any
					var ttl int32
					for _, e := range spec {
						switch e.Key {
						case "name":
							name, _ = e.Value.(string)
						case "key":
							keys, _ = e.Value.(bson.D)
						case "unique":
							unique, _ = e.Value.(bool)
						case "partialFilterExpression":
							partial = e.Value
						case "expireAfterSeconds":
							switch tv := e.Value.(type) {
							case int32:
								ttl = tv
							case int64:
								ttl = int32(tv)
							}
						}
					}
					if name == "_id_" || len(keys) == 0 {
						continue
					}
					ob := options.Index()
					if name != "" {
						ob.SetName(name)
					}
					if unique {
						ob.SetUnique(true)
					}
					if partial != nil {
						ob.SetPartialFilterExpression(partial)
					}
					if ttl > 0 {
						ob.SetExpireAfterSeconds(ttl)
					}
					models = append(models, mongo.IndexModel{Keys: keys, Options: ob})
				}
				if len(models) > 0 {
					if _, err := scol.Indexes().CreateMany(ctx, models); err != nil {
						log.Fatalf("%s.%s create indexes: %v", dbName, colName, err)
					}
				}

				// 2. Read all documents from MongoDB and write to ScyllaDB (idempotent ReplaceOne upsert by _id).
				cur, err := mcol.Find(ctx, bson.M{})
				if err != nil {
					log.Fatalf("%s.%s find: %v", dbName, colName, err)
				}
				var docs []bson.D
				if err := cur.All(ctx, &docs); err != nil {
					log.Fatalf("%s.%s read docs: %v", dbName, colName, err)
				}
				g, gctx := errgroup.WithContext(ctx)
				g.SetLimit(16)
				for _, doc := range docs {
					d := doc
					g.Go(func() error {
						var id any
						for _, e := range d {
							if e.Key == "_id" {
								id = e.Value
								break
							}
						}
						_, err := scol.ReplaceOne(gctx, bson.M{"_id": id}, d, options.Replace().SetUpsert(true))
						return err
					})
				}
				if err := g.Wait(); err != nil {
					log.Fatalf("%s.%s migrate docs: %v", dbName, colName, err)
				}
				totalDocs.Add(int64(len(docs)))
			}

			// 3. Full verification: count AND document-by-document parity!
			mCount, err := mcol.CountDocuments(ctx, bson.M{})
			if err != nil {
				log.Fatalf("%s.%s mongo count: %v", dbName, colName, err)
			}
			sCount, err := scol.CountDocuments(ctx, bson.M{})
			if err != nil {
				log.Fatalf("%s.%s scylla count: %v", dbName, colName, err)
			}
			if mCount != sCount {
				log.Fatalf("MISMATCH %s.%s: mongo=%d scylla=%d", dbName, colName, mCount, sCount)
			}

			cur, err := mcol.Find(ctx, bson.M{})
			if err != nil {
				log.Fatalf("%s.%s verify find: %v", dbName, colName, err)
			}
			var mDocs []bson.D
			if err := cur.All(ctx, &mDocs); err != nil {
				log.Fatalf("%s.%s verify read: %v", dbName, colName, err)
			}

			var mu sync.Mutex
			var mismatches []string
			g, gctx := errgroup.WithContext(ctx)
			g.SetLimit(16)
			for _, md := range mDocs {
				doc := md
				g.Go(func() error {
					var id any
					for _, e := range doc {
						if e.Key == "_id" {
							id = e.Value
							break
						}
					}
					var sd bson.D
					if err := scol.FindOne(gctx, bson.M{"_id": id}).Decode(&sd); err != nil {
						mu.Lock()
						mismatches = append(mismatches, fmt.Sprintf("_id=%v err=%v", id, err))
						mu.Unlock()
						return nil
					}
					// Compare BSON canonical bytes, falling back to key-order-independent reflect.DeepEqual on bson.M.
					mb, err1 := marshalCanonical(doc)
					sb, err2 := marshalCanonical(sd)
					if err1 != nil || err2 != nil || !bytes.Equal(mb, sb) {
						mm, e1 := decodeM(mb)
						sm, e2 := decodeM(sb)
						if e1 != nil || e2 != nil || !reflect.DeepEqual(mm, sm) {
							mu.Lock()
							mismatches = append(mismatches, fmt.Sprintf("_id=%v content mismatch (e1=%v e2=%v)", id, e1, e2))
							mu.Unlock()
						}
					}
					totalVerified.Add(1)
					return nil
				})
			}
			_ = g.Wait()
			if len(mismatches) > 0 {
				log.Fatalf("VERIFY FAILED %s.%s (%d mismatches, first: %s)", dbName, colName, len(mismatches), mismatches[0])
			}
			fmt.Printf("OK %s.%s: %d documents migrated & verified\n", dbName, colName, mCount)
		}
	}
	fmt.Printf("COMPLETE: %d documents migrated, %d verified with 0 mismatches.\n", totalDocs.Load(), totalVerified.Load())
}

func marshalCanonical(v any) ([]byte, error) {
	buf := new(bytes.Buffer)
	enc := bson.NewEncoder(bson.NewDocumentWriter(buf))
	enc.NilSliceAsEmpty()
	if err := enc.Encode(v); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

func decodeM(raw []byte) (bson.M, error) {
	var m bson.M
	dec := bson.NewDecoder(bson.NewDocumentReader(bytes.NewReader(raw)))
	dec.DefaultDocumentM()
	err := dec.Decode(&m)
	return m, err
}
