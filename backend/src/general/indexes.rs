//! Indexes. Every query names its company (tid), so nearly every index starts with it; the fields after it are the
//! query's equality fields, then its sort or range. Each relationship (a field holding another document's ID: cus_id,
//! lines.pro_id, r_items.pro_id, stl_id, conv_id, pay_id, aes_to, imgs, fld, par, firms, rec_id, act_id) is indexed
//! in every collection where something looks it up. A field that is only sometimes filled is indexed only where it is
//! filled (partial), so an index on a field the app does not use in that collection stays empty and costs nothing.
//!
//! Not indexed on purpose, as nothing looks them up by these: payments' inv_id, lines.rac_id, racks' sold (read by
//! _id), web orders' lnk_id, files' c_by, links' cus_id.

use std::collections::BTreeMap;

use bson::{doc, Bson, Document};

use super::guard::KINDS;
use super::store::col;
use super::A;
use crate::db::IndexModel;

/// RETIRED_INDEXES are indexes of earlier versions that a newer one starts with, so it serves their queries too, by
/// collection. They are dropped once every index of that collection is in place.
const RETIRED_INDEXES: [(&str, &[&str]); 4] = [
    ("audit", &["tid_1_rec_id_1_at_-1", "tid_1_entity_1_at_-1"]), // now with _id, the list's whole sort
    ("invoices", &["tid_1_lines.pro_id_1"]),                     // now with date, for a shop's top sellers
    ("links", &["tid_1_tpl_1"]),                                 // a link's site template, gone with the site builder
    ("product_labels", &["tid_1_bat_id_1"]),                     // now with c_at, so batch views stream in creation order
];

/// RETIRED_COLLECTIONS belonged to features that are gone (calls, removed 2026-11-08); each is dropped at start-up.
const RETIRED_COLLECTIONS: [&str; 1] = ["calls"];

/// RISK_LOG_TTL is how long a sign-in risk decision is kept (signins' TTL index): 30 days.
const RISK_LOG_TTL: i32 = 30 * 24 * 3600;

/// key builds an index on the company and the given fields (1 ascending, -1 descending).
fn key(fields: &[(&str, i32)]) -> Document {
    let mut d = doc! {"tid": 1};
    for (f, v) in fields {
        d.insert(*f, *v);
    }
    d
}

/// plain builds an index on the given fields, without the company.
fn plain(fields: &[(&str, i32)]) -> Document {
    let mut d = Document::new();
    for (f, v) in fields {
        d.insert(*f, *v);
    }
    d
}

fn one(field: &str) -> Document {
    doc! {field: 1}
}

fn m(keys: Document) -> IndexModel {
    IndexModel::new(keys)
}

/// filled keeps only the documents where the field holds text, so blanks never collide or take room.
fn filled(keys: Document, field: &str) -> IndexModel {
    IndexModel::new(keys).partial(doc! {field: {"$gt": ""}})
}

/// once allows a value on one document across all companies; blanks do not count.
fn once(field: &str) -> IndexModel {
    IndexModel::new(one(field)).unique().partial(doc! {field: {"$gt": ""}})
}

/// index_models lists every index by collection.
fn index_models() -> BTreeMap<String, Vec<IndexModel>> {
    let mut ix: BTreeMap<String, Vec<IndexModel>> = BTreeMap::new();
    let mut put = |name: &str, models: Vec<IndexModel>| ix.entry(name.to_string()).or_default().extend(models);
    // A business email is one account's: registered companies' are unique here, and a firm may share its owner's, so
    // firms (own set) are left out. A registered company stores no owner, which null matches. email_1_own_1 finds an
    // email on any company or firm, which the unique one (registered only) cannot. set.rc_on and set.pc_on: the hourly
    // rack and product auto-removes read only the companies that turned them on (productclear.rs reads set.pc_on_1).
    put(
        "companies",
        vec![
            m(one("slug")).unique(),
            once("uname"),
            m(one("email")).unique().partial(doc! {"email": {"$gt": ""}, "own": Bson::Null}),
            once("gstin"),
            m(plain(&[("email", 1), ("own", 1)])),
            m(one("set.rc_on")).partial(doc! {"set.rc_on": true}),
            m(one("set.pc_on")).partial(doc! {"set.pc_on": true}),
            // Discover shows the newest businesses of the reader's state.
            m(plain(&[("state", 1), ("c_at", -1)])),
            // A business's logo shows to any signed-in business (a bill received on AES prints with it): the image API
            // finds the company holding a logo by it, not by a walk through every company.
            filled(one("logo_img"), "logo_img"),
            m(one("del_at")).partial(doc! {"del_at": {"$exists": true}}),
        ],
    );
    // One user at most carries root (see claim_root). firms: the team of a firm includes the owner who runs it. del_at:
    // the hourly account deletion reads the accounts whose lock-in is over.
    put("users", vec![m(key(&[("email", 1)])).unique(), once("email"), once("uname"), m(one("root")).unique().partial(doc! {"root": true}), m(one("firms")), m(one("del_at")), filled(key(&[("role_id", 1)]), "role_id")]);
    // A company's own roles, and the people who have each.
    put("roles", vec![m(key(&[("name", 1)]))]);
    // CAD designs newest first, all of them (the CAD page) or the new and the taken ones apart (the Wax page).
    put("cads", vec![m(key(&[("c_at", -1)])), m(key(&[("status", 1), ("c_at", -1)]))]);
    // The company's own label APIs, by the slug layouts name them with.
    put("apis", vec![m(key(&[("slug", 1)])).unique()]);
    put("images", vec![m(key(&[("use", 1), ("c_at", -1)]))]);
    // Posts: a profile's grid by kind, newest first; a hashtag's; live stories by their end; and the clean-up of ended
    // stories across companies. Views are one a person a post (_id post/person): the owner lists a post's, and the story
    // row reads which of its stories a person opened.
    put(
        "posts",
        vec![
            m(key(&[("kind", 1), ("at", -1)])),
            m(key(&[("tags", 1), ("at", -1)])),
            m(key(&[("kind", 1), ("exp", 1)])),
            m(plain(&[("kind", 1), ("exp", 1)])),
            m(plain(&[("kind", 1), ("hot", -1), ("at", -1)])),
            m(key(&[("media.path", 1)])),
            m(plain(&[("tags", 1), ("at", -1)])),
        ],
    );
    put("post_views", vec![m(key(&[("pid", 1), ("at", -1)])), m(plain(&[("vu", 1), ("pid", 1)]))]);
    put("post_likes", vec![m(one("pid"))]);
    put("post_tags", vec![m(key(&[("n", -1), ("tag", 1)]))]);
    // Follows: who a business follows (a) and who follows it (b), newest first.
    put("follows", vec![m(plain(&[("a", 1), ("at", -1)])), m(plain(&[("b", 1), ("at", -1)]))]);
    put("biz_blocks", vec![m(one("a")), m(one("b"))]);
    put("profiles", vec![m(one("private")).partial(doc! {"private": true})]);
    // Uploads in parts: a company's open ones, and the clean-up of old ones.
    put("post_uploads", vec![m(one("tid")), m(one("at"))]);
    put("storage_uploads", vec![m(one("tid")), m(one("at"))]);
    // Messages: a company's conversations, latest first; a conversation's messages, newest first.
    put("chats", vec![m(plain(&[("m", 1), ("at", -1)]))]);
    put("chat_messages", vec![m(plain(&[("cid", 1), ("at", -1)]))]);
    // MCX prices (market.rs): the hourly and daily prices are read by symbol and time, newest first; the kept quotes
    // by symbol, contract and time, newest first.
    put("mcx_ticks", vec![m(plain(&[("sym", 1), ("at", -1)]))]);
    put("mcx_quotes", vec![m(plain(&[("sym", 1), ("exp", 1), ("at", -1)]))]);
    put("mcx_days", vec![m(plain(&[("sym", 1), ("day", -1)]))]);
    // Backups are of the whole database: the list and the last automatic one read across companies.
    put(
        "backups",
        vec![m(key(&[("c_at", -1)])), m(key(&[("auto", 1), ("c_at", -1)])), m(plain(&[("c_at", -1)])), m(plain(&[("auto", 1), ("all", 1), ("status", 1), ("c_at", -1)]))],
    );
    // The activity log lists newest first by at, then _id; each filter (record, kind of record, person, action) has an
    // index holding that whole sort, so a page never sorts the log in memory.
    put(
        "audit",
        vec![
            m(key(&[("at", -1), ("_id", -1)])),
            m(key(&[("rec_id", 1), ("at", -1), ("_id", -1)])),
            m(key(&[("entity", 1), ("at", -1), ("_id", -1)])),
            m(key(&[("act_id", 1), ("at", -1), ("_id", -1)])),
            m(key(&[("action", 1), ("at", -1), ("_id", -1)])),
            // The root console's Usage reads the whole server's latest days, across companies.
            m(plain(&[("at", -1)])),
        ],
    );
    put("notices", vec![m(key(&[("at", -1), ("_id", 1)])), m(key(&[("arch", 1), ("at", -1), ("_id", 1)]))]);
    // M-Pins open by device and company (_id, pin key); the sign-in page reads a device's (dev); a person's devices list
    // (oldest first), password changes and removing one (by ref) read by uid, with no company.
    put("mpins", vec![m(key(&[("uid", 1), ("ref", 1)])), m(one("dev")), m(plain(&[("uid", 1), ("c_at", 1)])), m(plain(&[("ref", 1), ("uid", 1)]))]);
    // Payment links: by their page's token and PhonePe's order ID; plan orders by account.
    put("pay_links", vec![once("tok"), m(key(&[("c_at", -1)])), m(key(&[("ord", 1)])), m(one("ords")), m(key(&[("web_id", 1)]))]);
    // AnnexOne's books of online payments: a business's shares newest first and those due; root's list of all, and the
    // settlements.
    put("pay_splits", vec![m(key(&[("at", -1)])), m(key(&[("st", 1), ("at", 1)])), m(plain(&[("st", 1), ("at", 1)])), m(plain(&[("at", -1)]))]);
    put("pay_settlements", vec![m(key(&[("at", -1)])), m(plain(&[("at", -1)]))]);
    put("plan_orders", vec![m(plain(&[("own", 1), ("c_at", -1)])), m(plain(&[("st", 1), ("c_at", -1)]))]);
    put("tickets", vec![m(one("trk")).unique(), m(key(&[("c_at", -1)]))]);
    put(
        "storage_items",
        vec![
            m(key(&[("parent", 1), ("type", -1), ("name", 1)])),
            m(key(&[("parent", 1), ("name", 1)])),
            m(key(&[("type", 1)])),
            m(key(&[("u_at", -1)])),
            m(one("share_tok")).unique().partial(doc! {"share_tok": {"$gt": ""}}),
        ],
    );
    // Annex Reminder lists a company's reminders soonest first; the reminder mailer reads, across companies, the
    // reminders that email (mail) due within the next days. An order or a plan's milestone finds the one reminder it
    // keeps.
    put(
        "reminders",
        vec![m(key(&[("due", 1), ("_id", 1)])), m(one("due")).partial(doc! {"mail": true}), m(key(&[("src_k", 1), ("src_id", 1)])).unique().partial(doc! {"src_k": {"$gt": ""}})],
    );
    // The planner lists a company's planners, the latest changed first, and hourly due-milestone checks read ms.due.
    put("planners", vec![m(key(&[("u_at", -1)])), filled(one("ms.due"), "ms.due")]);
    // AnnexOne Desktop: a printer token opens its computer by the token's hash; signing in again on a computer finds it
    // by the app's install ID; a password reset finds a person's computers by uid. Settings lists a company's computers
    // by name; a job goes to the default one, else the one seen last.
    put(
        "printing_devices",
        vec![
            once("tok_h"),
            m(key(&[("cid", 1)])).unique().partial(doc! {"cid": {"$gt": ""}}),
            m(one("uid")),
            m(key(&[("name", 1)])),
            m(key(&[("is_def", 1)])).partial(doc! {"is_def": true}),
            m(key(&[("seen", -1)])),
        ],
    );
    // A computer's waiting jobs when it connects, and a company's latest jobs. A job is kept for 90 days (TTL), its file
    // (the PDF a bill was sent with) for two: long enough to reprint, and the list stays small.
    put("printing_jobs", vec![m(key(&[("dev", 1), ("status", 1), ("c_at", 1)])), m(key(&[("c_at", -1)])), m(one("c_at")).ttl(90 * 24 * 3600)]);
    put("printing_layouts", vec![m(key(&[("u_at", -1)]))]);
    put("printing_files", vec![m(one("c_at")).ttl(2 * 24 * 3600)]);
    // Plans: one default at most. Subscriptions are by account (_id); a plan's accounts are counted before it is
    // deleted, and the root console lists them by their end.
    put("plans", vec![m(one("dflt")).unique().partial(doc! {"dflt": true})]);
    put("subscriptions", vec![m(plain(&[("plan", 1), ("to", 1)])), m(one("to"))]);
    // Problem reports: a company's newest first (and a person's own), every company's for the root console.
    put("problems", vec![m(key(&[("c_at", -1)])), m(key(&[("uid", 1), ("c_at", -1)])), m(plain(&[("status", 1), ("c_at", -1)])), m(plain(&[("c_at", -1)]))]);
    // The sign-in risk check's decisions: an account reads its logins' newest first; each goes RISK_LOG_TTL after it
    // happened.
    // The request log (reqlog.rs): a company's requests newest first. The TTL index lets the database drop each one 90
    // days on (the day files in LOG_DIR/requests keep them all).
    put("requests", vec![m(key(&[("at", -1), ("_id", -1)])), m(plain(&[("at", 1)])).ttl(super::reqlog::KEEP_SECS)]);
    put("signins", vec![m(plain(&[("lk", 1), ("at", -1)])), m(plain(&[("at", 1)])).ttl(RISK_LOG_TTL)]);
    // Blocks: the root console lists them newest first; start-up reads the ones still running.
    put("blocked_devices", vec![m(plain(&[("at", -1)])), m(plain(&[("lift_at", 1), ("until", 1)]))]);
    // Generated product labels: a unique tag per company for instant scan removal, plus product + newest-first, product
    // + range, and product + net-weight indexes for quick range queries.
    put(
        "product_labels",
        vec![
            m(key(&[("tag", 1)])).unique(),
            m(key(&[("pro_id", 1), ("c_at", -1)])),
            m(key(&[("pro_id", 1), ("rng_id", 1), ("c_at", -1)])),
            m(key(&[("pro_id", 1), ("net", 1)])),
            m(key(&[("bat_id", 1), ("c_at", 1)])),
        ],
    );
    put("label_batches", vec![m(key(&[("pro_id", 1), ("c_at", -1)])), m(key(&[("pro_id", 1), ("touch", 1), ("c_at", -1)]))]);
    put("product_label_counts", vec![m(key(&[("pro_id", 1)]))]);
    // Each kind of record has its own collection. Lists and search read one company's records newest first; the index
    // holds the list's whole sort, _id too, or every record would be sorted for each page. Codes are unique within a
    // company. The app's delta loads read what changed since a time (u_at).
    let live = m(key(&[("c_at", -1), ("_id", 1)])).name("live_1").partial(doc! {"is_delete": {"$ne": true}, "is_settle": {"$ne": true}});
    let mut kinds: Vec<&str> = KINDS.iter().map(|(k, _)| *k).collect();
    kinds.sort();
    kinds.push("settlements");
    for kind in kinds {
        put(kind, vec![m(key(&[("code", 1)])).unique(), m(key(&[("c_at", -1), ("_id", 1)])), m(key(&[("u_at", 1)])), live.clone()]);
    }
    // party: the documents that always have a party (customer or employee). Any other record may carry one too, and
    // deleting a customer or employee counts every record that points at it, so those index it where filled.
    let party = || m(key(&[("cus_id", 1)]));
    let party_if_any = || filled(key(&[("cus_id", 1)]), "cus_id");
    // Product and rack QR codes are unique among live ones, so a scan opens one record; a deleted one stores is_delete,
    // and a live one stores no is_delete, which null matches. qr_find serves search's exact match, which asks for any
    // record that is not deleted.
    let qr = || m(key(&[("qr", 1)])).unique().partial(doc! {"qr": {"$gt": ""}, "is_delete": Bson::Null});
    let qr_find = || m(key(&[("qr", 1), ("is_delete", 1)]));
    // names: search and lists find customers, employees, products and racks by name, and the records that point at them.
    let names = || m(key(&[("name", 1)]));
    let lines = || m(key(&[("lines.pro_id", 1)]));
    let settled = || filled(key(&[("stl_id", 1)]), "stl_id");
    let converted = || filled(key(&[("conv_id", 1)]), "conv_id");
    // AES looks across companies: invoices and payments that reached one, and customers holding its GSTIN or a username.
    let reached = || filled(plain(&[("aes_to", 1), ("aes_at", -1), ("_id", 1)]), "aes_to");
    // The signature an AES acceptance was signed with shows to both businesses: the image API finds the record by it.
    let signed = || filled(one("aes_accept.sign"), "aes_accept.sign");
    // A joining business finds the customers and products holding its phone number by their phone keys.
    let phoned = || m(one("phk")).partial(doc! {"phk": {"$exists": true}});
    // The low stock and low rack checks read only what has a minimum.
    let minimum = || m(key(&[("min_wt", 1)]));
    // Bills and works an affiliate partner brought: deleting the partner, or making them an employee again, counts them.
    let partner = || filled(key(&[("aff_id", 1)]), "aff_id");
    // A buyer on a shop is matched to a customer by GSTIN or phone.
    put(
        "customers",
        vec![party_if_any(), names(), filled(one("gstin"), "gstin"), filled(one("uname"), "uname"), filled(key(&[("gstin", 1)]), "gstin"), m(key(&[("phones", 1)])), phoned()],
    );
    // A shop lists one metal's products by group and name, and shows a photo only of a product it lists. Deleting a
    // customer counts the process steps made for them.
    put(
        "products",
        vec![
            party_if_any(),
            names(),
            qr(),
            qr_find(),
            phoned(),
            m(key(&[("c", 1), ("grp", 1), ("name", 1)])),
            m(key(&[("cat", 1)])).name("tid_1_cat_live").partial(doc! {"is_delete": {"$ne": true}, "cat": {"$gt": ""}}),
            m(key(&[("imgs", 1)])),
            minimum(),
            m(key(&[("st_grp.min_wt", 1)])),
            filled(key(&[("prc.cus_id", 1)]), "prc.cus_id"),
            filled(key(&[("prc.emp_id", 1)]), "prc.emp_id"),
            filled(key(&[("prc.emp_ids", 1)]), "prc.emp_ids"),
        ],
    );
    put("racks", vec![party_if_any(), names(), qr(), qr_find(), m(key(&[("r_items.pro_id", 1)])), minimum()]);
    // A shop's top sellers count the bills of its products over the last year.
    put("invoices", vec![party(), m(key(&[("lines.pro_id", 1), ("date", 1)])), settled(), reached(), signed(), m(key(&[("date", 1)])), partner()]);
    // Retail bills (their own table) have no customer; the Retail page reads them by date.
    put("retail", vec![party_if_any(), m(key(&[("lines.pro_id", 1), ("date", 1)])), m(key(&[("date", 1)])), partner()]);
    put("estimates", vec![party(), lines(), converted()]);
    // Purchase orders reach the business they are placed with (AES) as bills do: its AES page reads them by aes_to.
    put("orders", vec![party(), lines(), converted(), reached(), signed(), filled(one("due"), "due")]);
    put("payments", vec![party(), settled(), reached(), signed()]);
    put("expenses", vec![party_if_any()]);
    put("commodities", vec![party_if_any(), filled(key(&[("pay_id", 1)]), "pay_id"), m(key(&[("c", 1), ("date", 1)]))]);
    put("employees", vec![party_if_any(), names(), m(key(&[("e_type", 1)])).partial(doc! {"e_type": "self"})]);
    // A product's step counts the works that name it. A bill's or work's affiliate commission entry is a work found by
    // its source (aff_src). Unfinished works (open) are found across companies by the hourly late-work check, and by
    // company for Works; finished ones with a return date (dn_d) teach how long a template's works take.
    put(
        "works",
        vec![
            party(),
            settled(),
            filled(key(&[("prc_id", 1)]), "prc_id"),
            partner(),
            filled(key(&[("aff_src", 1)]), "aff_src"),
            filled(key(&[("prc_cus", 1)]), "prc_cus"),
            m(one("open")).partial(doc! {"open": true}),
            m(key(&[("open", 1)])).partial(doc! {"open": true}),
            filled(key(&[("dn_d", -1)]), "dn_d"),
        ],
    );
    put("wages", vec![party(), settled()]);
    // A settlement's party is in cus_id, the first field after the company here.
    put("settlements", vec![m(key(&[("cus_id", 1), ("c_at", -1)]))]);
    ix
}

/// ensure_indexes builds the unique indexes before the API serves, as they keep codes, emails, QR codes and tokens
/// from being taken twice (on a database that has them this is quick), and the rest in the background: a new index on
/// a large collection takes a while, and meanwhile queries only run slower. An index the database refuses is logged and
/// the rest go on; only a database that cannot be reached stops the start.
pub async fn ensure_indexes(a: &A) -> anyhow::Result<()> {
    let mut later: Vec<(String, IndexModel)> = Vec::new();
    for (name, models) in index_models() {
        for model in models {
            if !model.unique {
                later.push((name.clone(), model));
                continue;
            }
            if let Err(e) = col(a, &name).indexes().create_one(model.clone()).await {
                if e.is_timeout() {
                    anyhow::bail!("index on {name}: {e}");
                }
                tracing::warn!("index on {name} {:?} was not built: {e}", model.keys);
            }
        }
    }
    // The statistics' and predictions' own indexes, in their database.
    let stats = [
        ("ai_patterns", doc! {"tid": 1, "c": 1}),
        ("ai_pattern_checks", doc! {"tid": 1, "c": 1, "day": 1}),
        ("fc_predictions", doc! {"tid": 1, "c": 1, "st": 1, "to": 1}),
        ("fc_predictions", doc! {"tid": 1, "c": 1, "st": 1, "e_at": -1}),
        ("fc_predictions", doc! {"tid": 1, "c": 1, "st": 1, "hit": 1}),
    ];
    for (name, keys) in stats {
        if let Err(e) = a.stats.collection(name).indexes().create_one(IndexModel::new(keys)).await {
            tracing::warn!("statistics indexes: {e}");
        }
    }
    let b = a.clone();
    tokio::spawn(async move { build_indexes(&b, later).await });
    Ok(())
}

/// build_indexes builds the other indexes, then drops the retired ones of each collection that got all of its own.
async fn build_indexes(a: &A, later: Vec<(String, IndexModel)>) {
    for name in RETIRED_COLLECTIONS {
        if let Err(e) = a.db.collection(name).drop().await {
            tracing::warn!("dropping the old collection {name} failed: {e}");
        }
    }
    let mut refused: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut built = 0;
    for (name, model) in later {
        if a.quit.is_cancelled() {
            return; // the API is stopping; the next start finishes the job
        }
        let keys = model.keys.clone();
        match col(a, &name).indexes().create_one(model).await {
            Ok(_) => built += 1,
            Err(e) => {
                tracing::warn!("index on {name} {keys:?} was not built: {e}");
                refused.insert(name);
            }
        }
    }
    for (name, old) in RETIRED_INDEXES {
        if refused.contains(name) {
            continue; // its replacement may be missing, so the old one stays
        }
        for index in old {
            if let Ok(names) = col(a, name).indexes().list_names().await {
                if !names.iter().any(|n| n == index) {
                    continue;
                }
            }
            if let Err(e) = col(a, name).indexes().drop_one(index).await {
                tracing::warn!("dropping the old index {index} on {name} failed: {e}");
            }
        }
    }
    if !refused.is_empty() {
        tracing::warn!("indexes: {built} in place; some were not built (see above)");
    }
}
