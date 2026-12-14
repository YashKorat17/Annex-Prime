package app

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"log"
	"maps"
	"reflect"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"annexprime/backend/internal/docdb"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
	"sync"
)

// Each kind of record has a collection of its own, named after it: customers, products, racks, invoices,
// estimates, payments, orders, expenses, commodities (metal stock), employees, works, wages and settlements.
// A document holds its company (tid) and points at others by their IDs: an invoice at its customer (cus_id),
// its products (lines.pro_id) and racks (lines.rac_id), a rack at its products (r_items.pro_id). Names are
// never copied onto the documents that point at them; withNames reads them when a reply needs them.
// A document holds only the fields that have a value: zero numbers, blank text, false and empty lists are
// left out (omitempty), and saveRecord removes a field that was cleared.

// recordKinds are every record collection: the modules, and settlements.
var recordKinds = append(slices.Sorted(maps.Keys(kinds)), "settlements")

// martCollections are AnnexMart's (profiles, posts, reels, stories, follows, likes, blocks and chat). They live in a
// database of their own (MART_DATABASE), so the social side grows, is copied and is looked after apart from the books.
var martCollections = []string{"biz_blocks", "chat_messages", "chats", "follows", "post_likes", "post_tags", "post_views", "post_watches", "posts", "profiles", "reel_taste"}

// fileCollections describe the uploads: images, post and chat media, Storage's files and folders, files sent to a
// printer, and the files list of before Storage. They live in a database of their own (FILES_DATABASE), apart from
// the records that point at them; the bytes themselves stay in UPLOAD_DIR.
var fileCollections = []string{"files", "images", "post_uploads", "printing_files", "storage_items", "storage_uploads"}

// col is the collection a kind of record, or any collection by its name, lives in.
func (a *App) col(name string) *docdb.Collection { return a.dbOf(name).Collection(name) }

// databases are every database the app keeps: the main one, AnnexMart's, the uploads' and the statistics.
func (a *App) databases() []*docdb.Database { return []*docdb.Database{a.db, a.mart, a.files, a.statsDB()} }

// splitDatabases moves AnnexMart's and the uploads' collections out of the main database into their own (v1.39), and
// loses nothing on the way.
func (a *App) splitDatabases(ctx context.Context) {
	moving := append(slices.Clone(martCollections), fileCollections...)
	names, err := a.db.ListCollectionNames(ctx, bson.M{"name": bson.M{"$in": moving}})
	if err != nil {
		log.Printf("moving collections to their own databases: %v", err)
		return
	}
	for _, name := range names {
		if !slices.Contains(moving, name) {
			continue
		}
		from, to := a.db.Collection(name), a.col(name)
		n, err := from.CountDocuments(ctx, bson.M{}, options.Count().SetLimit(1))
		if err == nil && n == 0 {
			_ = from.Drop(ctx)
			continue
		}
		if err == nil {
			err = mergeCollection(ctx, from, to)
		}
		if err != nil {
			log.Printf("moving %s to the %s database failed; it stays in %s for now: %v", name, to.Database().Name(), a.db.Name(), err)
			continue
		}
		log.Printf("moved %s to the %s database", name, to.Database().Name())
	}
}

// mergeCollection copies the documents of from that to lacks, a thousand at a time, checks that every one of them is in
// to, and then drops from.
func mergeCollection(ctx context.Context, from, to *docdb.Collection) error {
	after := any(nil)
	for {
		filter := bson.M{}
		if after != nil {
			filter["_id"] = bson.M{"$gt": after}
		}
		cur, err := from.Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "_id", Value: 1}}).SetLimit(1000))
		if err != nil {
			return err
		}
		var docs []bson.Raw
		if err = cur.All(ctx, &docs); err != nil {
			return err
		}
		if len(docs) == 0 {
			break
		}
		ids, batch := bson.A{}, []any{}
		for _, d := range docs {
			ids, batch = append(ids, d.Lookup("_id")), append(batch, d)
		}
		after = ids[len(ids)-1]
		// A document already in to was written there after the move began, so it is the newer and stays.
		if _, err = to.InsertMany(ctx, batch, options.InsertMany().SetOrdered(false)); err != nil && !onlyDuplicates(err) {
			return err
		}
		if n, err := to.CountDocuments(ctx, bson.M{"_id": bson.M{"$in": ids}}); err != nil {
			return err
		} else if n != int64(len(ids)) {
			return fmt.Errorf("%d of %d documents did not arrive", int64(len(ids))-n, len(ids))
		}
	}
	return from.Drop(ctx)
}

// onlyDuplicates says whether every write an insert refused was refused for a document already there.
func onlyDuplicates(err error) bool {
	var bulk docdb.BulkWriteException
	if !errors.As(err, &bulk) || len(bulk.WriteErrors) == 0 {
		return false
	}
	for _, e := range bulk.WriteErrors {
		if e.Code != 11000 {
			return false
		}
	}
	return true
}

// dbOf is the database a collection lives in: AnnexMart's and the uploads' in their own, the rest in the main one.
func (a *App) dbOf(name string) *docdb.Database {
	switch {
	case slices.Contains(martCollections, name):
		return a.mart
	case slices.Contains(fileCollections, name):
		return a.files
	}
	return a.db
}

// findRecords reads records of one kind; they carry their kind, which is their collection and not stored.
func (a *App) findRecords(ctx context.Context, kind string, filter any, opts ...options.Lister[options.FindOptions]) ([]Record, error) {
	rows := []Record{}
	cur, err := a.col(kind).Find(ctx, filter, opts...)
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	for i := range rows {
		rows[i].Kind = kind
	}
	return rows, err
}

// readCompany reads a company by its ID, serving non-transaction reads from a 64-shard hot cache.
func (a *App) readCompany(ctx context.Context, id string, into *Company) error {
	fixRangeGroups := func(c *Company) {
		for i := range c.RangeGroups {
			if c.RangeGroups[i].ProductIDs == nil {
				c.RangeGroups[i].ProductIDs = []string{}
			}
		}
	}
	inTx := docdb.InTx(ctx)
	if !inTx {
		if raw, ok := a.hotCompanies.get(id); ok && bson.Unmarshal(raw, into) == nil {
			fixRangeGroups(into)
			return nil
		}
	}
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": id}).Decode(into); err != nil {
		return err
	}
	fixRangeGroups(into)
	if !inTx {
		if raw, err := bson.Marshal(into); err == nil {
			a.hotCompanies.put(id, raw)
		}
	}
	return nil
}

// findRecord reads one record of one kind.
func (a *App) findRecord(ctx context.Context, kind string, filter any, opts ...options.Lister[options.FindOneOptions]) (Record, error) {
	var r Record
	err := a.col(kind).FindOne(ctx, filter, opts...).Decode(&r)
	r.Kind = kind
	return r, err
}

// pageCursor is where a page of a list ends, for the next page to start after: the last record's creation time
// in milliseconds ("-" when it has none: those list last) and its ID.
func pageCursor(r Record) string {
	if r.CreatedAt.IsZero() {
		return "-." + r.ID
	}
	return strconv.FormatInt(r.CreatedAt.UnixMilli(), 10) + "." + r.ID
}

var errBadCursor = businessError("This list position is not valid; reload the page")

// pageAfter reads a page of a list newest first (c_at, then _id: the order of the list index) after the cursor,
// or the first page when after is blank, and the cursor for the next page ("" at the end). Each step reads one
// range of that index, so a page costs the same however far down the list it is: the rest of the cursor's own
// millisecond, then older records, then those without a time.
func (a *App) pageAfter(ctx context.Context, kind string, filter bson.M, after string, limit int64) ([]Record, string, error) {
	type step struct {
		where bson.M
		order bson.D
	}
	newest, byID := bson.D{{Key: "c_at", Value: -1}, {Key: "_id", Value: 1}}, bson.D{{Key: "_id", Value: 1}}
	steps := []step{{bson.M{}, newest}}
	if after != "" {
		at, id, found := strings.Cut(after, ".")
		if !found || id == "" || len(id) > 64 {
			return nil, "", errBadCursor
		}
		if at == "-" {
			steps = []step{{bson.M{"c_at": nil, "_id": bson.M{"$gt": id}}, byID}}
		} else {
			ms, err := strconv.ParseInt(at, 10, 64)
			if err != nil {
				return nil, "", errBadCursor
			}
			t := time.UnixMilli(ms).UTC()
			steps = []step{{bson.M{"c_at": t, "_id": bson.M{"$gt": id}}, byID}, {bson.M{"c_at": bson.M{"$lt": t}}, newest}, {bson.M{"c_at": nil}, byID}}
		}
	}
	rows := []Record{}
	for _, s := range steps {
		if int64(len(rows)) >= limit {
			break
		}
		found, err := a.findRecords(ctx, kind, merge(filter, s.where), options.Find().SetSort(s.order).SetLimit(limit-int64(len(rows))))
		if err != nil {
			return nil, "", err
		}
		rows = append(rows, found...)
	}
	next := ""
	if int64(len(rows)) == limit {
		next = pageCursor(rows[len(rows)-1])
	}
	return rows, next, nil
}

// countIn counts the documents matching filter across several kinds.
func (a *App) countIn(ctx context.Context, kinds []string, filter bson.M) (int64, error) {
	var total int64
	for _, kind := range kinds {
		n, err := a.col(kind).CountDocuments(ctx, filter)
		if err != nil {
			return total, err
		}
		total += n
	}
	return total, nil
}

// recordFields are every stored field of a record, except _id and tid, which name the document.
var recordFields = func() []string {
	out := []string{}
	t := reflect.TypeFor[Record]()
	for i := range t.NumField() {
		name, _, _ := strings.Cut(t.Field(i).Tag.Get("bson"), ",")
		if name != "" && name != "-" && name != "_id" && name != "tid" {
			out = append(out, name)
		}
	}
	return out
}()

// saveRecord writes a record, new or changed, as an upsert: the fields holding a value are set and every
// other field is removed, so a value cleared in the app leaves the document.
func (a *App) saveRecord(ctx context.Context, r Record) error {
	raw, err := bson.Marshal(r)
	if err != nil {
		return err
	}
	var all bson.D
	if err = bson.Unmarshal(raw, &all); err != nil {
		return err
	}
	doc := slices.DeleteFunc(all, func(e bson.E) bool { return e.Key == "_id" || e.Key == "tid" })
	unset := bson.M{}
	for _, f := range recordFields {
		if !slices.ContainsFunc(doc, func(e bson.E) bool { return e.Key == f }) {
			unset[f] = ""
		}
	}
	update := bson.M{"$set": doc}
	if len(unset) > 0 {
		update["$unset"] = unset
	}
	if _, err = a.col(r.Kind).UpdateOne(ctx, bson.M{"_id": r.ID, "tid": r.TenantID}, update, options.UpdateOne().SetUpsert(true)); err != nil {
		return err
	}
	// An order keeps its reminder in step with it: its due date, party and whether it is still open.
	return a.syncOrderReminder(ctx, r)
}

// saveNewRecord inserts a newly created record without an unnecessary existence lookup or $unset diff.
func (a *App) saveNewRecord(ctx context.Context, r Record) error {
	if _, err := a.col(r.Kind).InsertOne(ctx, r); err != nil {
		return err
	}
	return a.syncOrderReminder(ctx, r)
}

// setFields is an update that sets the fields holding a value and removes the empty ones, as saveRecord does.
func setFields(fields bson.M) bson.M {
	set, unset := bson.M{}, bson.M{}
	for k, v := range fields {
		if emptyValue(v) {
			unset[k] = ""
		} else {
			set[k] = v
		}
	}
	update := bson.M{}
	if len(set) > 0 {
		update["$set"] = set
	}
	if len(unset) > 0 {
		update["$unset"] = unset
	}
	return update
}

// emptyValue is what a document does not store: zero, blank, false, nil, or an empty list or map.
func emptyValue(v any) bool {
	if v == nil {
		return true
	}
	rv := reflect.ValueOf(v)
	switch rv.Kind() {
	case reflect.Slice, reflect.Map, reflect.String, reflect.Array:
		return rv.Len() == 0
	case reflect.Pointer, reflect.Interface:
		return rv.IsNil()
	}
	return rv.IsZero()
}

// held matches a stored field equal to v; a zero v is stored as no field at all, which this matches too.
func held(v any) any {
	if emptyValue(v) {
		return bson.M{"$in": bson.A{v, nil}}
	}
	return v
}

// merge returns a copy of a filter with more conditions.
func merge(a, b bson.M) bson.M {
	m := maps.Clone(a)
	maps.Copy(m, b)
	return m
}

// partyKind is the kind of party a record's cus_id points at.
func partyKind(r Record) string {
	if r.Kind == "settlements" {
		return r.Type
	}
	return partyOf(r.Kind)
}

// withNames fills the names records show but do not store, from the documents they point at: the party
// (customer or employee), each line's product and rack, each rack line's product, and the company an
// invoice reached. One query per collection, reading the name alone. A name that cannot be read stays
// blank: it only labels a record, so the reply still goes out.
func (a *App) withNames(ctx context.Context, rows []Record) {
	if len(rows) == 0 {
		return
	}
	type ref struct{ tid, id string }
	resolved := map[string]map[ref]string{}
	want := map[string]map[ref]string{}
	ask := func(kind, tid, id string) {
		if id == "" {
			return
		}
		if resolved[kind] == nil {
			resolved[kind] = map[ref]string{}
		}
		k := ref{tid, id}
		if _, done := resolved[kind][k]; done {
			return
		}
		if rawName, cached := a.hotNames.get(kind + "|" + tid + "|" + id); cached {
			resolved[kind][k] = string(rawName)
			return
		}
		if want[kind] == nil {
			want[kind] = map[ref]string{}
		}
		want[kind][k] = ""
	}
	for _, r := range rows {
		ask(partyKind(r), r.TenantID, r.CustomerID)
		for _, l := range r.Lines {
			ask("products", r.TenantID, l.ProductID)
			ask("racks", r.TenantID, l.RackID)
		}
		for _, i := range r.RackItems {
			ask("products", r.TenantID, i.ProductID)
		}
		ask("companies", "", r.AESTo)
	}
	if len(want) > 0 {
		var mu sync.Mutex
		var wg sync.WaitGroup
		for kind, refs := range want {
			kind, refs := kind, refs
			wg.Add(1)
			go func() {
				defer wg.Done()
				ids, tids := make([]string, 0, len(refs)), make([]string, 0, len(refs))
				seenIDs := make(map[string]bool, len(refs))
				for k := range refs {
					if !seenIDs[k.id] {
						seenIDs[k.id] = true
						ids = append(ids, k.id)
					}
					tids = append(tids, k.tid)
				}
				filter := bson.M{"_id": bson.M{"$in": ids}}
				if kind != "companies" {
					tids = slices.Compact(slices.Sorted(slices.Values(tids)))
					if len(tids) == 1 {
						filter["tid"] = tids[0]
					} else {
						filter["tid"] = bson.M{"$in": tids}
					}
				}
				cur, err := a.col(kind).Find(ctx, filter, options.Find().SetProjection(bson.M{"name": 1, "tid": 1}))
				var found []struct {
					ID   string `bson:"_id"`
					TID  string `bson:"tid"`
					Name string `bson:"name"`
				}
				if err == nil {
					err = cur.All(ctx, &found)
				}
				if err != nil {
					log.Printf("reading %s names failed: %v", kind, err)
					return
				}
				mu.Lock()
				for _, f := range found {
					if kind == "companies" {
						f.TID = ""
					}
					resolved[kind][ref{f.TID, f.ID}] = f.Name
					a.hotNames.put(kind+"|"+f.TID+"|"+f.ID, []byte(f.Name))
				}
				mu.Unlock()
			}()
		}
		wg.Wait()
	}
	name := func(kind, tid, id string) string { return resolved[kind][ref{tid, id}] }
	for i := range rows {
		r := &rows[i]
		r.Rev = revOf(*r)
		r.CustomerName = name(partyKind(*r), r.TenantID, r.CustomerID)
		r.AESName = name("companies", "", r.AESTo)
		for j := range r.Lines {
			if n := name("products", r.TenantID, r.Lines[j].ProductID); n != "" {
				r.Lines[j].Description = n
			}
			r.Lines[j].RackName = name("racks", r.TenantID, r.Lines[j].RackID)
		}
		for j := range r.RackItems {
			r.RackItems[j].ProductName = name("products", r.TenantID, r.RackItems[j].ProductID)
		}
	}
}

// revOf is a record's revision: a short tag that changes with every save, so a form can tell the record changed
// while it was open without the API sending when it was saved.
func revOf(r Record) string {
	if r.UpdatedAt.IsZero() {
		return ""
	}
	sum := sha256.Sum256([]byte(r.ID + "|" + strconv.FormatInt(r.UpdatedAt.UnixMilli(), 10)))
	return hex.EncodeToString(sum[:6])
}

// named is withNames for one record.
func (a *App) named(ctx context.Context, r Record) Record {
	rows := []Record{r}
	a.withNames(ctx, rows)
	return rows[0]
}

// lookup reads one text field (a name, a code) of the documents with these IDs in a collection, by ID; where
// narrows it, to one company say. Like withNames it labels a reply, so a failed read only leaves labels blank.
func (a *App) lookup(ctx context.Context, collection, field string, where bson.M, ids []string) map[string]string {
	out := map[string]string{}
	ids = slices.DeleteFunc(slices.Compact(slices.Sorted(slices.Values(ids))), func(id string) bool { return id == "" })
	if len(ids) == 0 {
		return out
	}
	cur, err := a.col(collection).Find(ctx, merge(where, bson.M{"_id": bson.M{"$in": ids}}), options.Find().SetProjection(bson.M{field: 1}))
	var found []bson.M
	if err == nil {
		err = cur.All(ctx, &found)
	}
	if err != nil {
		log.Printf("reading %s %s failed: %v", collection, field, err)
		return out
	}
	for _, f := range found {
		id, _ := f["_id"].(string)
		out[id], _ = f[field].(string)
	}
	return out
}

// nameIDs lists the IDs of a company's records of these kinds whose name holds q, for finding the documents
// that point at them; at most 500, which is more than a search shows.
func (a *App) nameIDs(ctx context.Context, tid, q string, kinds ...string) ([]string, error) {
	ids := []string{}
	for _, kind := range kinds {
		cur, err := a.col(kind).Find(ctx, bson.M{"tid": tid, "name": bson.M{"$regex": regexp.QuoteMeta(q), "$options": "i"}}, options.Find().SetProjection(bson.M{"_id": 1}).SetLimit(500))
		if err != nil {
			return nil, err
		}
		var found []struct {
			ID string `bson:"_id"`
		}
		if err = cur.All(ctx, &found); err != nil {
			return nil, err
		}
		for _, f := range found {
			ids = append(ids, f.ID)
		}
	}
	return ids, nil
}

// textFilter finds the records holding q: in their own fields (textMatch), or in the name of the party,
// product or rack they point at.
func (a *App) textFilter(ctx context.Context, tid, q string) (bson.A, error) {
	or := textMatch(q)
	parties, err := a.nameIDs(ctx, tid, q, "customers", "employees")
	if err != nil {
		return nil, err
	}
	products, err := a.nameIDs(ctx, tid, q, "products")
	if err != nil {
		return nil, err
	}
	racks, err := a.nameIDs(ctx, tid, q, "racks")
	if err != nil {
		return nil, err
	}
	if len(parties) > 0 {
		or = append(or, bson.M{"cus_id": bson.M{"$in": parties}})
	}
	if len(products) > 0 {
		or = append(or, bson.M{"lines.pro_id": bson.M{"$in": products}}, bson.M{"r_items.pro_id": bson.M{"$in": products}})
	}
	if len(racks) > 0 {
		or = append(or, bson.M{"lines.rac_id": bson.M{"$in": racks}})
	}
	return or, nil
}
