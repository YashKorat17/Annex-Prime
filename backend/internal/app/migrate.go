package app

import (
	"bytes"
	"cmp"
	"context"
	"errors"
	"io"
	"log"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Stored field renames from the first schema (long names) to short ones, per collection.
var shortNames = map[string]bson.M{
	"companies": {"currency": "cur", "createdAt": "c_at"},
	"users":     {"tenantId": "tid", "passwordHash": "pwd_h", "createdAt": "c_at"},
	"images":    {"tenantId": "tid", "createdAt": "c_at", "createdBy": "c_by"},
	"audit":     {"tenantId": "tid", "actorId": "act_id", "actorEmail": "act_em", "actorRole": "act_role", "recordId": "rec_id", "requestId": "req_id", "userAgent": "ua"},
	"records": {"tenantId": "tid", "businessName": "bus_n", "address": "addr", "openingFineGoldMg": "op_fg", "openingFineSilverMg": "op_fs", "openingPaise": "op_amt",
		"creditLimitPaise": "cr_lim", "debitLimitPaise": "dr_lim", "closingPaise": "cl_amt", "closingFineGoldMg": "cl_fg", "closingFineSilverMg": "cl_fs",
		"category": "cat", "qrCode": "qr", "images": "imgs", "saleRatePaise": "s_rate", "purchaseRatePaise": "p_rate", "saleWastageBps": "s_wst", "purchaseWastageBps": "p_wst",
		"minStockMg": "min_wt", "minTouchBps": "min_t", "maxTouchBps": "max_t", "weightMg": "wt", "ratePaise": "rate", "amountPaise": "amt", "paidPaise": "paid", "taxBps": "tax",
		"customerId": "cus_id", "customerName": "cus_n", "invoiceId": "inv_id", "direction": "dir", "fineMg": "fine", "comments": "cmts", "convertedId": "conv_id",
		"dueDate": "due", "createdAt": "c_at", "updatedAt": "u_at", "deletedAt": "d_at", "deletedBy": "d_by"},
}

const schemaVersion = 12

// migrate upgrades stored documents once per database, one schema step at a time.
func (a *App) migrate(ctx context.Context) error {
	meta := a.db.Collection("meta")
	var m struct {
		V int `bson:"v"`
	}
	if err := meta.FindOne(ctx, bson.M{"_id": "schema"}).Decode(&m); err != nil && !errors.Is(err, mongo.ErrNoDocuments) {
		return err
	}
	if m.V >= schemaVersion {
		return nil
	}
	for _, step := range []struct {
		v  int
		up func(context.Context) error
	}{{2, a.migrateShortNames}, {3, a.migrateMetalStock}, {4, a.migrateMetalCodes}, {5, a.migrateTitleNames}, {6, a.migrateUploads}, {7, a.migrateUniqueEmail}, {8, a.migrateAES}, {9, a.migrateListIndexes}, {10, a.migrateMetalData}, {11, a.migrateMetalData}, {12, a.migrateFirms}} {
		if m.V < step.v {
			if err := step.up(ctx); err != nil {
				return err
			}
		}
	}
	_, err := meta.UpdateOne(ctx, bson.M{"_id": "schema"}, bson.M{"$set": bson.M{"v": schemaVersion}}, options.UpdateOne().SetUpsert(true))
	return err
}

// migrateShortNames upgrades documents written before short field names.
// Old indexes name the old fields, so they are dropped; New recreates the current ones.
func (a *App) migrateShortNames(ctx context.Context) error {
	records := a.db.Collection("records")
	// Earlier upgrades, still written against the long names.
	for _, step := range []struct {
		filter bson.M
		update any
	}{
		{bson.M{"is_delete": bson.M{"$exists": false}, "archived": true}, bson.M{"$set": bson.M{"is_delete": true}}},
		{bson.M{"is_delete": bson.M{"$exists": false}}, bson.M{"$set": bson.M{"is_delete": false}}},
		{bson.M{"kind": "customers", "phones": bson.M{"$exists": false}, "phone": bson.M{"$gt": ""}}, bson.A{bson.M{"$set": bson.M{"phones": bson.A{"$phone"}}}}},
		{bson.M{"kind": "customers", "closingPaise": bson.M{"$exists": false}, "cl_amt": bson.M{"$exists": false}}, bson.A{bson.M{"$set": bson.M{"closingPaise": bson.M{"$ifNull": bson.A{"$openingPaise", 0}}, "closingFineGoldMg": bson.M{"$ifNull": bson.A{"$openingFineGoldMg", 0}}, "closingFineSilverMg": bson.M{"$ifNull": bson.A{"$openingFineSilverMg", 0}}}}}},
	} {
		if _, err := records.UpdateMany(ctx, step.filter, step.update); err != nil {
			return err
		}
	}
	existing, err := a.db.ListCollectionNames(ctx, bson.M{})
	if err != nil {
		return err
	}
	for name, renames := range shortNames {
		if !slices.Contains(existing, name) {
			continue
		}
		if err = a.db.Collection(name).Indexes().DropAll(ctx); err != nil {
			return err
		}
		if _, err = a.db.Collection(name).UpdateMany(ctx, bson.M{}, bson.M{"$rename": renames}); err != nil {
			return err
		}
	}
	// Array entries cannot be renamed in place; rebuild them. Old lines held a bag count × one bag weight.
	bagWt := bson.M{"$multiply": bson.A{bson.M{"$ifNull": bson.A{"$$l.bagCount", 0}}, bson.M{"$ifNull": bson.A{"$$l.bagWeightMg", 0}}}}
	line := bson.M{"pro_id": "$$l.productId", "desc": "$$l.description", "hsn": "$$l.hsn", "metal": "$$l.metal", "touch": "$$l.touchBps", "wt": "$$l.weightMg", "bags": bson.M{"$cond": bson.A{bson.M{"$gt": bson.A{"$$l.bagCount", 0}}, bson.A{bson.M{"cnt": "$$l.bagCount", "bag_wt": "$$l.bagWeightMg"}}, bson.A{}}},
		"bag_c": bson.M{"$ifNull": bson.A{"$$l.bagCount", 0}}, "bag_wt": bagWt,
		"net": bson.M{"$cond": bson.A{bson.M{"$gt": bson.A{"$$l.netWeightMg", 0}}, "$$l.netWeightMg", bson.M{"$subtract": bson.A{"$$l.weightMg", bagWt}}}},
		"wst": "$$l.wastageBps", "fine": "$$l.fineMg", "rate_t": bson.M{"$ifNull": bson.A{"$$l.rateType", "weight"}}, "pcs": "$$l.pieces", "rate": "$$l.ratePaise",
		"tax": "$$l.taxBps", "amt": "$$l.amountPaise", "tax_amt": "$$l.taxPaise"}
	if _, err = records.UpdateMany(ctx, bson.M{"lines.productId": bson.M{"$exists": true}}, bson.A{bson.M{"$set": bson.M{"lines": bson.M{"$map": bson.M{"input": "$lines", "as": "l", "in": line}}}}}); err != nil {
		return err
	}
	_, err = records.UpdateMany(ctx, bson.M{"stocks": bson.M{"$exists": true}}, bson.A{bson.M{"$set": bson.M{"stk": bson.M{"$map": bson.M{"input": "$stocks", "as": "s", "in": bson.M{"touch": "$$s.touchBps", "wt": "$$s.weightMg"}}}}}, bson.M{"$unset": "stocks"}})
	return err
}

// migrateMetalStock turns the earlier metal lots into "in" entries of metal stock and
// starts each company's gold and silver balance at the total of those entries.
func (a *App) migrateMetalStock(ctx context.Context) error {
	records := a.db.Collection("records")
	if _, err := records.UpdateMany(ctx, bson.M{"kind": "commodities", "dir": bson.M{"$nin": bson.A{"in", "out"}}}, bson.M{"$set": bson.M{"dir": "in"}}); err != nil {
		return err
	}
	cur, err := records.Aggregate(ctx, bson.A{
		bson.M{"$match": bson.M{"kind": "commodities", "is_delete": bson.M{"$ne": true}}},
		bson.M{"$group": bson.M{"_id": bson.M{"tid": "$tid", "metal": "$metal"}, "wt": bson.M{"$sum": bson.M{"$cond": bson.A{bson.M{"$eq": bson.A{"$dir", "out"}}, bson.M{"$multiply": bson.A{"$wt", -1}}, "$wt"}}}}},
	})
	if err != nil {
		return err
	}
	var sums []struct {
		ID struct{ TID, Metal string } `bson:"_id"`
		Wt int64                       `bson:"wt"`
	}
	if err = cur.All(ctx, &sums); err != nil {
		return err
	}
	for _, s := range sums {
		field := map[string]string{"Gold": "fg", "Silver": "fs"}[s.ID.Metal]
		if field == "" {
			continue
		}
		if _, err = a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": s.ID.TID}, bson.M{"$set": bson.M{field: s.Wt}}); err != nil {
			return err
		}
	}
	return nil
}

// migrateMetalCodes is schema 4: upgradeRecords on the whole database.
func (a *App) migrateMetalCodes(ctx context.Context) error { return a.upgradeRecords(ctx, "") }

// migrateTitleNames is schema 5: schema 4 stored names in all capitals; they now keep only each
// word's first letter capital, for team members and business details too.
func (a *App) migrateTitleNames(ctx context.Context) error {
	if err := a.titleNames(ctx, "users", bson.M{}, "name"); err != nil {
		return err
	}
	if err := a.titleNames(ctx, "companies", bson.M{}, "name", "city", "state"); err != nil {
		return err
	}
	return a.titleNames(ctx, "records", bson.M{}, recordNames...)
}

// migrateUploads is schema 6: image bytes kept in MongoDB, and files kept as FILES_DIR/<company>/<id>,
// move under UPLOAD_DIR. The old FILES_DIR copies stay until you delete them.
func (a *App) migrateUploads(ctx context.Context) error {
	return a.moveUploads(ctx, "", func(tid, id string) (io.ReadCloser, error) {
		return os.Open(filepath.Join(a.cfg.FilesDir, tid, id))
	})
}

// migrateUniqueEmail is schema 7: an email now belongs to one account, and New's unique index on
// users.email needs the plain index gone. A new database has neither that index nor the collection.
func (a *App) migrateUniqueEmail(ctx context.Context) error {
	err := a.db.Collection("users").Indexes().DropOne(ctx, "email_1")
	var cmd mongo.CommandError
	if errors.As(err, &cmd) && (cmd.Code == 26 || cmd.Code == 27) {
		return nil
	}
	return err
}

// migrateFirms is schema 12: an owner's account runs several firms (see firms.go). Every company so far was
// registered on its own, so its owner is blank; the unique business email index is rebuilt over those only,
// since a firm may carry its owner's email.
func (a *App) migrateFirms(ctx context.Context) error {
	if _, err := a.db.Collection("companies").UpdateMany(ctx, bson.M{"own": bson.M{"$exists": false}}, bson.M{"$set": bson.M{"own": ""}}); err != nil {
		return err
	}
	err := a.db.Collection("companies").Indexes().DropOne(ctx, "email_1")
	var cmd mongo.CommandError
	if errors.As(err, &cmd) && (cmd.Code == 26 || cmd.Code == 27) {
		return nil
	}
	return err
}

// migrateAES is schema 8: customers holding a company's GSTIN wait for their seller on the AES page; no
// notices go out, as nothing has changed for anyone.
func (a *App) migrateAES(ctx context.Context) error {
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{})
	if err != nil {
		return err
	}
	var cos []Company
	if err = cur.All(ctx, &cos); err != nil {
		return err
	}
	for _, co := range cos {
		if _, _, err = a.claimInvoices(ctx, co); err != nil {
			return err
		}
	}
	return nil
}

// migrateListIndexes is schema 9: New builds list indexes that hold the whole sort, _id too, so these
// shorter ones have no reads left and would only slow every save. A new database has none of them.
func (a *App) migrateListIndexes(ctx context.Context) error {
	for _, ix := range []struct{ collection, name string }{{"records", "tid_1_kind_1_c_at_-1"}, {"records", "aes_to_1_aes_at_-1"}, {"audit", "tid_1_at_-1"}, {"notices", "tid_1_at_-1"}} {
		err := a.db.Collection(ix.collection).Indexes().DropOne(ctx, ix.name)
		var cmd mongo.CommandError
		if err != nil && !(errors.As(err, &cmd) && (cmd.Code == 26 || cmd.Code == 27)) {
			return err
		}
	}
	return nil
}

// moveUploads stores under UPLOAD_DIR what earlier versions kept elsewhere: image bytes in MongoDB
// (data) and files that oldFile reads (FILES_DIR, or a restored backup's files/<id>). Each record
// is updated only after its bytes are written, so it is safe to repeat. tid "" means every company.
func (a *App) moveUploads(ctx context.Context, tid string, oldFile func(tid, id string) (io.ReadCloser, error)) error {
	where, companies := bson.M{}, bson.M{}
	if tid != "" {
		where["tid"], companies["_id"] = tid, tid
	}
	cur, err := a.db.Collection("companies").Find(ctx, companies)
	if err != nil {
		return err
	}
	var cos []Company
	if err = cur.All(ctx, &cos); err != nil {
		return err
	}
	// A company's print signature goes to signatures; every other image is a product photo.
	signs := map[string]bool{}
	for _, co := range cos {
		if co.Print != nil {
			signs[co.Print.SignImage] = true
		}
	}
	images := a.db.Collection("images")
	cur, err = images.Find(ctx, merge(where, bson.M{"data": bson.M{"$exists": true}}))
	if err != nil {
		return err
	}
	defer cur.Close(ctx)
	for cur.Next(ctx) {
		var old struct {
			ID   string    `bson:"_id"`
			TID  string    `bson:"tid"`
			Type string    `bson:"type"`
			Data []byte    `bson:"data"`
			At   time.Time `bson:"c_at"`
		}
		if err = cur.Decode(&old); err != nil {
			return err
		}
		use := "products"
		if signs[old.ID] {
			use = "signatures"
		}
		rel := uploadRel(old.TID, use, old.ID, cmp.Or(imageExt[old.Type], ".jpg"), old.At)
		if err = writeFile(a.uploadPath(rel), bytes.NewReader(old.Data)); err != nil {
			return err
		}
		if _, err = images.UpdateOne(ctx, bson.M{"_id": old.ID}, bson.M{"$set": bson.M{"use": use, "name": "", "size": len(old.Data), "path": rel}, "$unset": bson.M{"data": ""}}); err != nil {
			return err
		}
	}
	if err = cur.Err(); err != nil {
		return err
	}
	files := a.db.Collection("files")
	fcur, err := files.Find(ctx, merge(where, bson.M{"path": bson.M{"$exists": false}}))
	if err != nil {
		return err
	}
	var rows []File
	if err = fcur.All(ctx, &rows); err != nil {
		return err
	}
	for _, f := range rows {
		rel := uploadRel(f.TenantID, "files", f.ID, strings.ToLower(filepath.Ext(f.Name)), f.CreatedAt)
		src, e := oldFile(f.TenantID, f.ID)
		if e != nil {
			log.Printf("uploads: file %s (%s) is missing from the old storage: %v", f.ID, f.Name, e)
			continue
		}
		err = writeFile(a.uploadPath(rel), src)
		src.Close()
		if err != nil {
			return err
		}
		if _, err = files.UpdateOne(ctx, bson.M{"_id": f.ID}, bson.M{"$set": bson.M{"path": rel}}); err != nil {
			return err
		}
	}
	return nil
}

// merge returns a copy of a filter with more conditions.
func merge(a, b bson.M) bson.M {
	m := maps.Clone(a)
	maps.Copy(m, b)
	return m
}

// recordNames are the stored name fields of records; "lines.desc" is desc in each entry of lines.
var recordNames = []string{"name", "bus_n", "cat", "cus_n", "lines.desc", "r_items.pro_n", "st_grp.name"}

// titleNames rewrites the given name fields of matching documents with titleWords.
func (a *App) titleNames(ctx context.Context, collection string, filter bson.M, fields ...string) error {
	col := a.db.Collection(collection)
	cur, err := col.Find(ctx, filter)
	if err != nil {
		return err
	}
	defer cur.Close(ctx)
	for cur.Next(ctx) {
		var doc bson.M
		if err = cur.Decode(&doc); err != nil {
			return err
		}
		set := bson.M{}
		for _, f := range fields {
			top, sub, nested := strings.Cut(f, ".")
			if !nested {
				if s, ok := doc[f].(string); ok && s != titleWords(s) {
					set[f] = titleWords(s)
				}
				continue
			}
			entries, ok := doc[top].(bson.A)
			changed := false
			for _, x := range entries {
				if m, ok := x.(bson.M); ok {
					if s, ok := m[sub].(string); ok && s != titleWords(s) {
						m[sub], changed = titleWords(s), true
					}
				}
			}
			if ok && changed {
				set[top] = entries
			}
		}
		if len(set) > 0 {
			if _, err = col.UpdateOne(ctx, bson.M{"_id": doc["_id"]}, bson.M{"$set": set}); err != nil {
				return err
			}
		}
	}
	return cur.Err()
}

// migrateMetalData is schema 10 and 11: upgradeMetals on every company (11 gave customers, employees,
// expenses and works their metal).
func (a *App) migrateMetalData(ctx context.Context) error {
	cur, err := a.db.Collection("companies").Find(ctx, bson.M{})
	if err != nil {
		return err
	}
	var companies []Company
	if err = cur.All(ctx, &companies); err != nil {
		return err
	}
	for _, c := range companies {
		if err = a.upgradeMetals(ctx, c); err != nil {
			return err
		}
	}
	return nil
}

// upgradeMetals keeps one metal's data out of another's. Racks, which belonged to no metal, take their
// products' metal, or the company's when empty. A customer's amount, one sum for every metal, is split per
// metal: each other metal's bills and payments go to it, and the rest, the opening amount with it, to the
// company's metal. It runs once on the whole database, and after each restore (old backups hold old
// documents); racks with a metal and customers already split are left alone, so it is safe to repeat.
// Since schema 11 every metal is a book of its own: expenses, employees and their works and work payments
// without a metal take the company's; a customer without metals takes every metal it has a document or a
// balance in, or the company's.
func (a *App) upgradeMetals(ctx context.Context, company Company) error {
	records := a.db.Collection("records")
	home := settingsOf(company).Metal
	if _, err := records.UpdateMany(ctx, bson.M{"tid": company.ID, "kind": bson.M{"$in": bson.A{"expenses", "employees", "works", "wages"}}, "c": bson.M{"$in": bson.A{nil, ""}}}, bson.M{"$set": bson.M{"c": metalBSON(home)}}); err != nil {
		return err
	}
	pc, err := records.Find(ctx, bson.M{"tid": company.ID, "kind": "customers", "cs.0": bson.M{"$exists": false}})
	if err != nil {
		return err
	}
	var bare []Record
	if err = pc.All(ctx, &bare); err != nil {
		return err
	}
	for _, p := range bare {
		var used []string
		if err = records.Distinct(ctx, "c", bson.M{"tid": company.ID, "cus_id": p.ID, "kind": bson.M{"$in": bson.A{"invoices", "estimates", "orders", "payments"}}, "c": bson.M{"$nin": bson.A{nil, ""}}}).Decode(&used); err != nil {
			return err
		}
		in := map[string]bool{}
		for _, code := range used {
			in[code] = true
		}
		for _, m := range metalsOf(settingsOf(company)) {
			if metal := Metal(m.Name); p.closingFine(metal) != 0 || p.openingFine(metal) != 0 || p.ClosingAmounts[m.Name] != 0 || p.OpeningAmounts[m.Name] != 0 {
				in[metalBSON(metal)] = true
			}
		}
		if len(in) == 0 {
			in[metalBSON(home)] = true
		}
		if _, err = records.UpdateOne(ctx, bson.M{"_id": p.ID}, bson.M{"$set": bson.M{"cs": slices.Sorted(maps.Keys(in))}}); err != nil {
			return err
		}
	}
	cur, err := records.Find(ctx, bson.M{"tid": company.ID, "kind": "racks", "c": bson.M{"$in": bson.A{nil, ""}}})
	if err != nil {
		return err
	}
	var racks []Record
	if err = cur.All(ctx, &racks); err != nil {
		return err
	}
	for _, r := range racks {
		ids := []string{}
		for _, i := range r.RackItems {
			ids = append(ids, i.ProductID)
		}
		count := map[Metal]int{}
		if len(ids) > 0 {
			pc, e := records.Find(ctx, bson.M{"_id": bson.M{"$in": ids}, "tid": company.ID})
			if e != nil {
				return e
			}
			var products []Record
			if e = pc.All(ctx, &products); e != nil {
				return e
			}
			for _, p := range products {
				if p.Metal != "" {
					count[p.Metal]++
				}
			}
		}
		metal := home
		for m, n := range count {
			if n > count[metal] || (n == count[metal] && m < metal) {
				metal = m
			}
		}
		if _, err = records.UpdateOne(ctx, bson.M{"_id": r.ID}, bson.M{"$set": bson.M{"c": metalBSON(metal)}}); err != nil {
			return err
		}
	}
	cur, err = records.Find(ctx, bson.M{"tid": company.ID, "kind": "customers", "op_ax": bson.M{"$exists": false}, "cl_ax": bson.M{"$exists": false}, "$or": bson.A{bson.M{"op_amt": bson.M{"$nin": bson.A{0, nil}}}, bson.M{"cl_amt": bson.M{"$nin": bson.A{0, nil}}}}})
	if err != nil {
		return err
	}
	var parties []Record
	if err = cur.All(ctx, &parties); err != nil {
		return err
	}
	for _, p := range parties {
		dc, e := records.Find(ctx, bson.M{"tid": company.ID, "cus_id": p.ID, "kind": bson.M{"$in": bson.A{"invoices", "payments"}}, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}, "status": bson.M{"$ne": "draft"}})
		if e != nil {
			return e
		}
		var docs []Record
		if e = dc.All(ctx, &docs); e != nil {
			return e
		}
		closing := map[string]int64{}
		for _, d := range docs {
			if d.Metal == "" || d.Metal == home {
				continue
			}
			if d.Kind == "invoices" {
				closing[string(d.Metal)] += invoiceSign[typeOf(d.Type)] * d.AmountPaise
			} else {
				sign := map[string]int64{"received": 1, "paid": -1}[d.Direction]
				closing[string(d.Metal)] += -sign*d.AmountPaise + sign*d.CutPaise
			}
		}
		closing[string(home)] += p.ClosingPaise - sumAmounts(closing)
		if _, e = records.UpdateOne(ctx, bson.M{"_id": p.ID}, bson.M{"$set": bson.M{"op_ax": nonZero(map[string]int64{string(home): p.OpeningPaise}), "cl_ax": nonZero(closing)}}); e != nil {
			return e
		}
	}
	return nil
}

// upgradeRecords brings records to schema 5: names with capital first letters; metal stored as c: "G" or "S"
// (on lines too); invoices, estimates and orders tagged with their lines' metal; and payments
// holding cash, fine and rate cut side by side instead of one mode. It runs on the whole database
// once, and on one company's records after each restore (old backups hold old documents).
// Every step is safe to repeat.
func (a *App) upgradeRecords(ctx context.Context, tid string) error {
	records := a.db.Collection("records")
	where := func(m bson.M) bson.M {
		if tid != "" {
			m["tid"] = tid
		}
		return m
	}
	if err := a.titleNames(ctx, "records", where(bson.M{}), recordNames...); err != nil {
		return err
	}
	code := func(f string) bson.M {
		return bson.M{"$switch": bson.M{"branches": bson.A{bson.M{"case": bson.M{"$eq": bson.A{f, "Gold"}}, "then": "G"}, bson.M{"case": bson.M{"$eq": bson.A{f, "Silver"}}, "then": "S"}}, "default": ""}}
	}
	// each rebuilds every entry of an array field, leaving documents without the array alone.
	each := func(field string, in any) bson.M {
		return bson.M{"$cond": bson.A{bson.M{"$isArray": "$" + field}, bson.M{"$map": bson.M{"input": "$" + field, "as": "x", "in": in}}, "$" + field}}
	}
	// A bill takes its lines' metal: G, S or a metal the company added (Brass); lines without one were Gold.
	firstLine := bson.M{"$let": bson.M{"vars": bson.M{"m": bson.M{"$first": "$lines.c"}}, "in": bson.M{"$cond": bson.A{bson.M{"$gt": bson.A{bson.M{"$strLenCP": bson.M{"$ifNull": bson.A{"$$m", ""}}}, 0}}, "$$m", "G"}}}}
	for _, step := range []struct {
		filter bson.M
		update any
	}{
		{where(bson.M{"metal": bson.M{"$exists": true}}), bson.A{bson.M{"$set": bson.M{"c": code("$metal")}}, bson.M{"$unset": "metal"}}},
		{where(bson.M{"lines.metal": bson.M{"$exists": true}}), bson.A{bson.M{"$set": bson.M{"lines": each("lines", bson.M{"$mergeObjects": bson.A{bson.M{"$unsetField": bson.M{"field": "metal", "input": "$$x"}}, bson.M{"c": code("$$x.metal")}}})}}}},
		{where(bson.M{"kind": bson.M{"$in": bson.A{"invoices", "estimates", "orders"}}}), bson.A{bson.M{"$set": bson.M{"c": firstLine}}}},
		{where(bson.M{"kind": "customers", "c": bson.M{"$ne": ""}}), bson.M{"$set": bson.M{"c": ""}}},
		// A rate-cut payment held its cut fine and amount in fine and amt.
		{where(bson.M{"kind": "payments", "mode": "rate_cut"}), bson.A{bson.M{"$set": bson.M{"cut_fine": "$fine", "cut_amt": "$amt", "fine": 0, "amt": 0}}}},
		{where(bson.M{"mode": bson.M{"$exists": true}}), bson.M{"$unset": bson.M{"mode": ""}}},
	} {
		if _, err := records.UpdateMany(ctx, step.filter, step.update); err != nil {
			return err
		}
	}
	// Cash payments had no metal: they take their invoice's, or Gold.
	cur, err := records.Find(ctx, where(bson.M{"kind": "payments", "c": bson.M{"$in": bson.A{nil, ""}}}))
	if err != nil {
		return err
	}
	var pays []struct {
		ID  string `bson:"_id"`
		Inv string `bson:"inv_id"`
	}
	if err = cur.All(ctx, &pays); err != nil {
		return err
	}
	for _, p := range pays {
		var inv struct {
			C string `bson:"c"`
		}
		if p.Inv != "" {
			_ = records.FindOne(ctx, bson.M{"_id": p.Inv}).Decode(&inv)
		}
		if _, err = records.UpdateOne(ctx, bson.M{"_id": p.ID}, bson.M{"$set": bson.M{"c": cmp.Or(inv.C, "G")}}); err != nil {
			return err
		}
	}
	return nil
}
