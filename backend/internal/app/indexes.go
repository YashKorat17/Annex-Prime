package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"time"

	"annexprime/backend/internal/docdb"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
)

// Indexes. Every query names its company (tid), so nearly every index starts with it; the fields after it are
// the query's equality fields, then its sort or range. Each relationship (a field holding another document's ID:
// cus_id, lines.pro_id, r_items.pro_id, stl_id, conv_id, pay_id, aes_to, imgs, fld, par, firms, rec_id, act_id)
// is indexed in every collection where something looks it up. A field that is only sometimes filled is indexed
// only where it is filled (partial), so an index on a field the app does not use in that collection stays empty
// and costs nothing.
//
// Not indexed on purpose, as nothing looks them up by these: payments' inv_id, lines.rac_id, racks' sold (read by
// _id), web orders' lnk_id, files' c_by, links' cus_id.

// retiredIndexes are indexes of earlier versions that a newer one starts with, so it serves their queries too,
// by collection. They are dropped once every index of that collection is in place.
var retiredIndexes = map[string][]string{
	"audit":          {"tid_1_rec_id_1_at_-1", "tid_1_entity_1_at_-1"}, // now with _id, the list's whole sort
	"invoices":       {"tid_1_lines.pro_id_1"},                         // now with date, for a shop's top sellers
	"links":          {"tid_1_tpl_1"},                                  // a link's site template, gone with the site builder
	"product_labels": {"tid_1_bat_id_1"},                               // now with c_at, so batch views stream in creation order
}

// retiredCollections belonged to features that are gone (calls, removed 2026-11-08); each is dropped at start-up.
var retiredCollections = []string{"calls"}

// indexModels lists every index by collection.
func indexModels() map[string][]docdb.IndexModel {
	// key builds an index on the company and the given fields (1 ascending, -1 descending).
	key := func(fields ...any) bson.D {
		d := bson.D{{Key: "tid", Value: 1}}
		for i := 0; i+1 < len(fields); i += 2 {
			d = append(d, bson.E{Key: fields[i].(string), Value: fields[i+1]})
		}
		return d
	}
	one := func(field string) bson.D { return bson.D{{Key: field, Value: 1}} }
	unique := func() *options.IndexOptionsBuilder { return options.Index().SetUnique(true) }
	// filled keeps only the documents where the field holds text, so blanks never collide or take room.
	filled := func(field string) *options.IndexOptionsBuilder {
		return options.Index().SetPartialFilterExpression(bson.M{field: bson.M{"$gt": ""}})
	}
	// once allows a value on one document across all companies; blanks do not count.
	once := func(field string) docdb.IndexModel {
		return docdb.IndexModel{Keys: one(field), Options: unique().SetPartialFilterExpression(bson.M{field: bson.M{"$gt": ""}})}
	}
	indexes := map[string][]docdb.IndexModel{
		// A business email is one account's: registered companies' are unique here, and a firm may share its owner's
		// (see emailFree), so firms (own set) are left out. A registered company stores no owner, which null matches.
		// email_1_own_1 finds an email on any company or firm, which the unique one (registered only) cannot.
		// set.rc_on: the hourly rack auto-remove reads only the companies that turned it on.
		"companies": {
			{Keys: one("slug"), Options: unique()},
			once("uname"),
			{Keys: one("email"), Options: unique().SetPartialFilterExpression(bson.M{"email": bson.M{"$gt": ""}, "own": nil})},
			once("gstin"),
			{Keys: bson.D{{Key: "email", Value: 1}, {Key: "own", Value: 1}}},
			{Keys: one("set.rc_on"), Options: options.Index().SetPartialFilterExpression(bson.M{"set.rc_on": true})},
			// Discover shows the newest businesses of the reader's state.
			{Keys: bson.D{{Key: "state", Value: 1}, {Key: "c_at", Value: -1}}},
			// A business's logo shows to any signed-in business (a bill received on AES prints with it): the image API finds
			// the company holding a logo by it, not by a walk through every company (images.go).
			{Keys: one("logo_img"), Options: filled("logo_img")},
			{Keys: one("del_at"), Options: options.Index().SetPartialFilterExpression(bson.M{"del_at": bson.M{"$exists": true}})},
		},
		// One user at most carries root (see claimRoot). firms: the team of a firm includes the owner who runs it.
		// del_at: the hourly account deletion reads the accounts whose lock-in is over.
		"users": {
			{Keys: key("email", 1), Options: unique()}, once("email"), once("uname"),
			{Keys: one("root"), Options: unique().SetPartialFilterExpression(bson.M{"root": true})},
			{Keys: one("firms")},
			{Keys: one("del_at")},
		},
		"images": {{Keys: key("use", 1, "c_at", -1)}},
		// Posts (posts.go): a profile's grid by kind, newest first; a hashtag's; live stories by their end; and the
		// clean-up of ended stories across companies. Views are one a person a post (_id post/person): the owner lists a
		// post's, and the story row reads which of its stories a person opened.
		"posts":      {{Keys: key("kind", 1, "at", -1)}, {Keys: key("tags", 1, "at", -1)}, {Keys: key("kind", 1, "exp", 1)}, {Keys: bson.D{{Key: "kind", Value: 1}, {Key: "exp", Value: 1}}}, {Keys: bson.D{{Key: "kind", Value: 1}, {Key: "hot", Value: -1}, {Key: "at", Value: -1}}}, {Keys: key("media.path", 1)}, {Keys: bson.D{{Key: "tags", Value: 1}, {Key: "at", Value: -1}}}},
		"post_views": {{Keys: key("pid", 1, "at", -1)}, {Keys: bson.D{{Key: "vu", Value: 1}, {Key: "pid", Value: 1}}}},
		"post_likes": {{Keys: one("pid")}},
		"post_tags":  {{Keys: key("n", -1, "tag", 1)}},
		// Follows (follows.go): who a business follows (a) and who follows it (b), newest first.
		"follows":    {{Keys: bson.D{{Key: "a", Value: 1}, {Key: "at", Value: -1}}}, {Keys: bson.D{{Key: "b", Value: 1}, {Key: "at", Value: -1}}}},
		"biz_blocks": {{Keys: one("a")}, {Keys: one("b")}},
		"profiles": {{Keys: one("private"), Options: options.Index().SetPartialFilterExpression(bson.M{"private": true})}},
		// Uploads in parts: a company's open ones, and the clean-up of old ones.
		"post_uploads":    {{Keys: one("tid")}, {Keys: one("at")}},
		"storage_uploads": {{Keys: one("tid")}, {Keys: one("at")}},
		// Messages (chat.go): a company's conversations, latest first; a conversation's messages, newest first.
		"chats":         {{Keys: bson.D{{Key: "m", Value: 1}, {Key: "at", Value: -1}}}},
		"chat_messages": {{Keys: bson.D{{Key: "cid", Value: 1}, {Key: "at", Value: -1}}}},
		// Backups are of the whole database: the list and the last automatic one read across companies.
		"backups": {{Keys: key("c_at", -1)}, {Keys: key("auto", 1, "c_at", -1)}, {Keys: bson.D{{Key: "c_at", Value: -1}}}, {Keys: bson.D{{Key: "auto", Value: 1}, {Key: "all", Value: 1}, {Key: "status", Value: 1}, {Key: "c_at", Value: -1}}}},
		// The activity log lists newest first by at, then _id; each filter (record, kind of record, person,
		// action) has an index holding that whole sort, so a page never sorts the log in memory.
		"audit": {
			{Keys: key("at", -1, "_id", -1)},
			{Keys: key("rec_id", 1, "at", -1, "_id", -1)},
			{Keys: key("entity", 1, "at", -1, "_id", -1)},
			{Keys: key("act_id", 1, "at", -1, "_id", -1)},
			{Keys: key("action", 1, "at", -1, "_id", -1)},
			// The root console's Usage reads the whole server's latest days, across companies (usage.go).
			{Keys: bson.D{{Key: "at", Value: -1}}},
		},
		"notices": {{Keys: key("at", -1, "_id", 1)}, {Keys: key("arch", 1, "at", -1, "_id", 1)}},
		// M-Pins open by device and company (_id, pinKey); the sign-in page reads a device's (dev); a person's devices
		// list (oldest first), password changes and removing one (by ref) read by uid, with no company.
		"mpins": {{Keys: key("uid", 1, "ref", 1)}, {Keys: one("dev")}, {Keys: bson.D{{Key: "uid", Value: 1}, {Key: "c_at", Value: 1}}}, {Keys: bson.D{{Key: "ref", Value: 1}, {Key: "uid", Value: 1}}}},
		// A link opens by its token, or a shop by its own web address. A customer's user ID is unique within the company that gave it.
		// Payment links (payments.go): by their page's token and PhonePe's order ID; plan orders by account.
		"pay_links": {once("tok"), {Keys: key("c_at", -1)}, {Keys: key("ord", 1)}, {Keys: one("ords")}, {Keys: key("web_id", 1)}},
		// AnnexOne's books of online payments (splits.go): a business's shares newest first and those due; root's list
		// of all, and the settlements.
		"pay_splits":      {{Keys: key("at", -1)}, {Keys: key("st", 1, "at", 1)}, {Keys: bson.D{{Key: "st", Value: 1}, {Key: "at", Value: 1}}}, {Keys: bson.D{{Key: "at", Value: -1}}}},
		"pay_settlements": {{Keys: key("at", -1)}, {Keys: bson.D{{Key: "at", Value: -1}}}},
		"plan_orders":   {{Keys: bson.D{{Key: "own", Value: 1}, {Key: "c_at", Value: -1}}}, {Keys: bson.D{{Key: "st", Value: 1}, {Key: "c_at", Value: -1}}}},
		"tickets":    {{Keys: one("trk"), Options: unique()}, {Keys: key("c_at", -1)}},
		"storage_items": {
			{Keys: key("parent", 1, "type", -1, "name", 1)},
			{Keys: key("parent", 1, "name", 1)},
			{Keys: key("type", 1)},
			{Keys: key("u_at", -1)},
			{Keys: one("share_tok"), Options: unique().SetPartialFilterExpression(bson.M{"share_tok": bson.M{"$gt": ""}})},
		},
		// Annex Reminder lists a company's reminders soonest first; the reminder mailer reads, across companies, the
		// reminders that email (mail) due within the next days.
		// An order or a plan's milestone finds the one reminder it keeps (remindlinks.go).
		"reminders": {{Keys: key("due", 1, "_id", 1)}, {Keys: one("due"), Options: options.Index().SetPartialFilterExpression(bson.M{"mail": true})},
			{Keys: key("src_k", 1, "src_id", 1), Options: unique().SetPartialFilterExpression(bson.M{"src_k": bson.M{"$gt": ""}})}},
		// The planner lists a company's planners, the latest changed first, and hourly due-milestone checks read ms.due.
		"planners": {{Keys: key("u_at", -1)}, {Keys: one("ms.due"), Options: filled("ms.due")}},
		// AnnexOne Desktop (printer.go): a printer token opens its computer by the token's hash; signing in again on
		// a computer finds it by the app's install ID; a password reset finds a person's computers by uid. Settings lists
		// a company's computers by name; a job goes to the default one, else the one seen last.
		"printing_devices": {once("tok_h"), {Keys: key("cid", 1), Options: unique().SetPartialFilterExpression(bson.M{"cid": bson.M{"$gt": ""}})}, {Keys: one("uid")},
			{Keys: key("name", 1)}, {Keys: key("is_def", 1), Options: options.Index().SetPartialFilterExpression(bson.M{"is_def": true})}, {Keys: key("seen", -1)}},
		// A computer's waiting jobs when it connects, and a company's latest jobs. A job is kept for 90 days (TTL), its
		// file (printing_files, the PDF a bill was sent with) for two: long enough to reprint, and the list stays small.
		"printing_jobs":    {{Keys: key("dev", 1, "status", 1, "c_at", 1)}, {Keys: key("c_at", -1)}, {Keys: one("c_at"), Options: options.Index().SetExpireAfterSeconds(90 * 24 * 3600)}},
		"printing_layouts": {{Keys: key("u_at", -1)}},
		"printing_files":   {{Keys: one("c_at"), Options: options.Index().SetExpireAfterSeconds(2 * 24 * 3600)}},
		// Plans (plans.go): one default at most. Subscriptions are by account (_id); a plan's accounts are counted
		// before it is deleted, and the root console lists them by their end.
		"plans":         {{Keys: one("dflt"), Options: unique().SetPartialFilterExpression(bson.M{"dflt": true})}},
		"subscriptions": {{Keys: bson.D{{Key: "plan", Value: 1}, {Key: "to", Value: 1}}}, {Keys: one("to")}},
		// Problem reports: a company's newest first (and a person's own), every company's for the root console.
		"problems": {{Keys: key("c_at", -1)}, {Keys: key("uid", 1, "c_at", -1)}, {Keys: bson.D{{Key: "status", Value: 1}, {Key: "c_at", Value: -1}}}, {Keys: bson.D{{Key: "c_at", Value: -1}}}},
		// The sign-in risk check's decisions (risk.go): an account reads its logins' newest first; MongoDB removes each
		// riskLogTTL after it happened.
		"signins": {{Keys: bson.D{{Key: "lk", Value: 1}, {Key: "at", Value: -1}}}, {Keys: bson.D{{Key: "at", Value: 1}}, Options: options.Index().SetExpireAfterSeconds(int32(riskLogTTL / time.Second))}},
		// Blocks (block.go): the root console lists them newest first; start-up reads the ones still running.
		"blocked_devices": {{Keys: bson.D{{Key: "at", Value: -1}}}, {Keys: bson.D{{Key: "lift_at", Value: 1}, {Key: "until", Value: 1}}}},
		// Generated product labels (labels.go): unique tag per company for instant scan removal,
		// plus product + newest-first, product + range, and product + net-weight indexes for <10ms range queries.
		"product_labels":       {{Keys: key("tag", 1), Options: unique()}, {Keys: key("pro_id", 1, "c_at", -1)}, {Keys: key("pro_id", 1, "rng_id", 1, "c_at", -1)}, {Keys: key("pro_id", 1, "net", 1)}, {Keys: key("bat_id", 1, "c_at", 1)}},
		"label_batches":        {{Keys: key("pro_id", 1, "c_at", -1)}, {Keys: key("pro_id", 1, "touch", 1, "c_at", -1)}},
		"product_label_counts": {{Keys: key("pro_id", 1)}},
	}
	// Each kind of record has its own collection. Lists and search read one company's records newest first; the
	// index holds the list's whole sort, _id too, or MongoDB would sort every record for each page. Codes are
	// unique within a company. The app's delta loads read what changed since a time (u_at, see changedSince).
	live := docdb.IndexModel{
		Keys:    key("c_at", -1, "_id", 1),
		Options: options.Index().SetName("live_1").SetPartialFilterExpression(bson.M{"is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}),
	}
	for _, kind := range recordKinds {
		indexes[kind] = []docdb.IndexModel{{Keys: key("code", 1), Options: unique()}, {Keys: key("c_at", -1, "_id", 1)}, {Keys: key("u_at", 1)}, live}
	}
	// party: the documents that always have a party (customer or employee). Any other record may carry one too,
	// and deleting a customer or employee counts every record that points at it, so those index it where filled.
	party, partyIfAny := docdb.IndexModel{Keys: key("cus_id", 1)}, docdb.IndexModel{Keys: key("cus_id", 1), Options: filled("cus_id")}
	// Product and rack QR codes are unique among live ones, so a scan opens one record; a deleted one stores
	// is_delete, and a live one stores no is_delete, which null matches. qrFind serves search's exact match,
	// which asks for any record that is not deleted.
	qr := docdb.IndexModel{Keys: key("qr", 1), Options: unique().SetPartialFilterExpression(bson.M{"qr": bson.M{"$gt": ""}, "is_delete": nil})}
	qrFind := docdb.IndexModel{Keys: key("qr", 1, "is_delete", 1)}
	// names: search and lists find customers, employees, products and racks by name, and the records that point at them.
	names := docdb.IndexModel{Keys: key("name", 1)}
	lines, settled := docdb.IndexModel{Keys: key("lines.pro_id", 1)}, docdb.IndexModel{Keys: key("stl_id", 1), Options: filled("stl_id")}
	converted := docdb.IndexModel{Keys: key("conv_id", 1), Options: filled("conv_id")}
	// AES looks across companies: invoices and payments that reached one, and customers holding its GSTIN or a username.
	reached := docdb.IndexModel{Keys: bson.D{{Key: "aes_to", Value: 1}, {Key: "aes_at", Value: -1}, {Key: "_id", Value: 1}}, Options: filled("aes_to")}
	// The signature an AES acceptance was signed with shows to both businesses: the image API finds the record by it (images.go).
	signed := docdb.IndexModel{Keys: one("aes_accept.sign"), Options: filled("aes_accept.sign")}
	// A joining business finds the customers and products holding its phone number by their phone keys (phonekeys.go).
	phoned := docdb.IndexModel{Keys: one("phk"), Options: options.Index().SetPartialFilterExpression(bson.M{"phk": bson.M{"$exists": true}})}
	// The low stock and low rack checks read only what has a minimum.
	minimum := docdb.IndexModel{Keys: key("min_wt", 1)}
	// Bills and works an affiliate partner brought: deleting the partner, or making them an employee again, counts them.
	partner := docdb.IndexModel{Keys: key("aff_id", 1), Options: filled("aff_id")}
	for kind, more := range map[string][]docdb.IndexModel{
		// A buyer on a shop is matched to a customer by GSTIN or phone.
		"customers": {partyIfAny, names, {Keys: one("gstin"), Options: filled("gstin")}, {Keys: one("uname"), Options: filled("uname")}, {Keys: key("gstin", 1), Options: filled("gstin")}, {Keys: key("phones", 1)}, phoned},
		// A shop lists one metal's products by group and name, and shows a photo only of a product it lists.
		// Deleting a customer counts the process steps made for them (see process.go).
		"products": {partyIfAny, names, qr, qrFind, phoned, {Keys: key("c", 1, "grp", 1, "name", 1)}, {Keys: key("cat", 1), Options: options.Index().SetName("tid_1_cat_live").SetPartialFilterExpression(bson.M{"is_delete": bson.M{"$ne": true}, "cat": bson.M{"$gt": ""}})}, {Keys: key("imgs", 1)}, minimum, {Keys: key("st_grp.min_wt", 1)}, {Keys: key("prc.cus_id", 1), Options: filled("prc.cus_id")}, {Keys: key("prc.emp_id", 1), Options: filled("prc.emp_id")}, {Keys: key("prc.emp_ids", 1), Options: filled("prc.emp_ids")}},
		"racks":    {partyIfAny, names, qr, qrFind, {Keys: key("r_items.pro_id", 1)}, minimum},
		// A shop's top sellers count the bills of its products over the last year.
		"invoices": {party, {Keys: key("lines.pro_id", 1, "date", 1)}, settled, reached, signed, {Keys: key("date", 1)}, partner},
		// Retail bills (their own table) have no customer; the Retail page reads them by date.
		"retail":      {partyIfAny, {Keys: key("lines.pro_id", 1, "date", 1)}, {Keys: key("date", 1)}, partner},
		"estimates":   {party, lines, converted},
		// Purchase orders reach the business they are placed with (AES) as bills do: its AES page reads them by aes_to.
		"orders":      {party, lines, converted, reached, signed, {Keys: one("due"), Options: filled("due")}},
		"payments":    {party, settled, reached, signed},
		"expenses":    {partyIfAny},
		"commodities": {partyIfAny, {Keys: key("pay_id", 1), Options: filled("pay_id")}, {Keys: key("c", 1, "date", 1)}},
		"employees":   {partyIfAny, names, {Keys: key("e_type", 1), Options: options.Index().SetPartialFilterExpression(bson.M{"e_type": "self"})}},
		// A product's step counts the works that name it (see releaseProcess).
		// A bill's or work's affiliate commission entry is a work found by its source (aff_src, see affiliate.go).
		// Unfinished works (open) are found across companies by the hourly late-work check, and by company for Works;
		// finished ones with a return date (dn_d) teach how long a template's works take (workdue.go).
		"works": {party, settled, {Keys: key("prc_id", 1), Options: filled("prc_id")}, partner, {Keys: key("aff_src", 1), Options: filled("aff_src")}, {Keys: key("prc_cus", 1), Options: filled("prc_cus")},
			{Keys: one("open"), Options: options.Index().SetPartialFilterExpression(bson.M{"open": true})}, {Keys: key("open", 1), Options: options.Index().SetPartialFilterExpression(bson.M{"open": true})},
			{Keys: key("dn_d", -1), Options: filled("dn_d")}},
		"wages": {party, settled},
		// A settlement's party is in cus_id, the first field after the company here.
		"settlements": {{Keys: key("cus_id", 1, "c_at", -1)}},
	} {
		indexes[kind] = append(indexes[kind], more...)
	}
	return indexes
}

// uniqueIndex reports whether an index keeps its values unique.
func uniqueIndex(m docdb.IndexModel) bool {
	if m.Options == nil {
		return false
	}
	var o options.IndexOptions
	for _, set := range m.Options.List() {
		_ = set(&o)
	}
	return o.Unique != nil && *o.Unique
}

// ensureIndexes builds the unique indexes before the API serves, as they keep codes, emails, QR codes and
// tokens from being taken twice (on a database that has them, as every one made before does, this is quick),
// and the rest in the background: a new index on a large collection can take minutes, and meanwhile queries
// only run slower. An index the database refuses (one an older version left with the same name or fields and
// other options, say) is logged and the rest go on; only a database that cannot be reached stops the start.
func (a *App) ensureIndexes(ctx context.Context) error {
	later := map[string][]docdb.IndexModel{}
	for name, models := range indexModels() {
		for _, m := range models {
			if !uniqueIndex(m) {
				later[name] = append(later[name], m)
				continue
			}
			if _, err := a.col(name).Indexes().CreateOne(ctx, m); err != nil {
				if docdb.IsTimeout(err) || errors.Is(err, context.DeadlineExceeded) {
					return fmt.Errorf("index on %s: %w", name, err)
				}
				log.Printf("index on %s %v was not built: %v", name, m.Keys, err)
			}
		}
	}
	if err := a.ensureStatsIndexes(ctx); err != nil {
		log.Printf("statistics indexes: %v", err)
	}
	if err := a.ensureForecastIndexes(ctx); err != nil {
		log.Printf("prediction indexes: %v", err)
	}
	go safely("indexes", func() { a.buildIndexes(later) })
	return nil
}

// buildIndexes builds the other indexes, then drops the retired ones of each collection that got all of its own.
// MongoDB keeps taking reads and writes while it builds.
func (a *App) buildIndexes(later map[string][]docdb.IndexModel) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Hour)
	defer cancel()
	refused, built := map[string]bool{}, 0
	for _, name := range retiredCollections {
		if err := a.db.Collection(name).Drop(ctx); err != nil {
			log.Printf("dropping the old collection %s failed: %v", name, err)
		}
	}
	for name, models := range later {
		for _, m := range models {
			select {
			case <-a.quit:
				return // the API is stopping; the next start finishes the job
			default:
			}
			if _, err := a.col(name).Indexes().CreateOne(ctx, m); err != nil {
				log.Printf("index on %s %v was not built: %v", name, m.Keys, err)
				refused[name] = true
				continue
			}
			built++
		}
	}
	for name, old := range retiredIndexes {
		if refused[name] {
			continue // its replacement may be missing, so the old one stays
		}
		for _, index := range old {
			if err := a.col(name).Indexes().DropOne(ctx, index); err != nil {
				log.Printf("dropping the old index %s on %s failed: %v", index, name, err)
			}
		}
	}
	if len(refused) > 0 {
		log.Printf("indexes: %d in place; some were not built (see above)", built)
	}
}
