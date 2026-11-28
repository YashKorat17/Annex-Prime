package app

import (
	"archive/zip"
	"bufio"
	"cmp"
	"compress/flate"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"log"
	"maps"
	"mime"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Backups are of everything the app keeps, every company's, and only the root account sees them (see claimRoot). A
// backup is a zip holding manifest.json, one <collection>.jsonl per collection of every database (MongoDB canonical
// extended JSON, so dates survive): the main one, AnnexMart's, the uploads' and the statistics; and uploads/<path>
// for every file in UPLOAD_DIR: product, logo and signature images, post, reel and chat media, Storage's files and
// folders. Version 5 is all of that, the manifest naming each collection's database; version 4 is the main database
// alone, from before AnnexMart and the uploads had databases of their own, and restores into the databases each
// collection lives in now; version 3 is one company's, as backups were made before (BACKUP_DIR/<company>/<id>.zip),
// and such a backup still restores that company. Older ones do not restore.
const (
	maxBackupUpload = 1 << 30
	backupVersion   = 5
	wholeBackup     = 4
	companyBackup   = 3
	keepAutoBackups = 7
	// What a backup may unpack to. An uploaded zip is untrusted: a few MB of zip can claim terabytes.
	maxBackupDocs  = 1 << 30
	maxBackupBytes = 8 << 30
)

// notBackedUp are the collections a backup leaves out: the list of backups itself, and M-Pins, whose short PINs
// would fall to a guess offline; a restore keeps both as they are.
var notBackedUp = []string{"backups", "mpins"}

// keptHashes are the collections whose password and M-Pin hashes stay on the server (accounts, firms, links): a backup
// can be downloaded, and a hash in it could be cracked offline to take over an account, a firm or a customer link. A
// restore keeps the hashes each account, firm and link has now.
var keptHashes = []string{"users", "companies"}

// secretKeys are the fields that hold them: a password's hash, a firm M-Pin's hash and its length.
var secretKeys = []string{"pwd_h", "pin_h", "pin_n"}

func secretKey(e bson.E) bool { return slices.Contains(secretKeys, e.Key) }

// backupDoc is what a backup keeps of one document: everything but a password or M-Pin hash.
func backupDoc(raw bson.Raw) (any, error) {
	if !slices.ContainsFunc(secretKeys, func(k string) bool { _, err := raw.LookupErr(k); return err == nil }) {
		return raw, nil
	}
	var d bson.D
	if err := bson.Unmarshal(raw, &d); err != nil {
		return nil, err
	}
	return slices.DeleteFunc(d, secretKey), nil
}

type backupManifest struct {
	Version     int              `json:"version"`
	CompanyID   string           `json:"companyId,omitempty"` // a company backup (version 3)
	Company     string           `json:"company,omitempty"`
	Database    string           `json:"database,omitempty"` // a whole-database backup: the database it was taken of
	Collections []string         `json:"collections,omitempty"`
	// Databases names each collection's database by its part: main, mart, files or statistics (version 5).
	Databases map[string][]string `json:"databases,omitempty"`
	Uploads   int64               `json:"uploads,omitempty"` // the files in uploads/
	CreatedAt   time.Time        `json:"createdAt"`
	Counts      map[string]int64 `json:"counts"`
}

// backupPath is where a backup's zip lives: BACKUP_DIR/database/<id>.zip, or BACKUP_DIR/<company>/<id>.zip for a
// company backup made before.
func (a *App) backupPath(b Backup) string {
	if b.Whole {
		return filepath.Join(a.cfg.BackupDir, "database", b.ID+".zip")
	}
	return filepath.Join(a.cfg.BackupDir, b.TenantID, b.ID+".zip")
}

// runBackup writes the zip for a backup document that is already saved as running.
func (a *App) runBackup(ctx context.Context, b Backup) Backup {
	counts, size, err := a.writeBackup(ctx, a.backupPath(b))
	b.Status, b.Size, b.Counts = "ready", size, bson.M{}
	for k, v := range counts {
		b.Counts[k] = v
	}
	if err != nil {
		log.Printf("backup %s failed: %v", b.ID, err)
		b.Status, b.Error = "failed", "The backup could not be written; see the API log"
	}
	if _, e := a.db.Collection("backups").ReplaceOne(context.Background(), bson.M{"_id": b.ID}, b); e != nil {
		log.Printf("backup %s: saving its status failed: %v", b.ID, e)
	}
	a.changed(b.TenantID, "backups", "") // the root account's company, when root started it
	return b
}

// backupParts are the databases a backup holds, by the part of the app each is (its name in the manifest).
func (a *App) backupParts() map[string]*mongo.Database {
	return map[string]*mongo.Database{"main": a.db, "mart": a.mart, "files": a.files, "statistics": a.statsDB()}
}

// backedUp are the collections a backup holds, by part, each list sorted. A collection's file in the zip is named
// after it alone, so a name found in two databases (none is, by design) is kept from the first part only.
func (a *App) backedUp(ctx context.Context) (map[string][]string, error) {
	out, seen, dbs := map[string][]string{}, map[string]bool{}, a.backupParts()
	for _, part := range []string{"main", "mart", "files", "statistics"} {
		names, err := dbs[part].ListCollectionNames(ctx, bson.M{})
		if err != nil {
			return nil, err
		}
		names = slices.DeleteFunc(names, func(n string) bool { return seen[n] || slices.Contains(notBackedUp, n) || strings.HasPrefix(n, "system.") })
		slices.Sort(names)
		for _, n := range names {
			seen[n] = true
		}
		out[part] = names
	}
	return out, nil
}

// writeBackup writes every collection of every database, and every file in UPLOAD_DIR, to one zip.
func (a *App) writeBackup(ctx context.Context, path string) (map[string]int64, int64, error) {
	counts := map[string]int64{}
	parts, err := a.backedUp(ctx)
	if err != nil {
		return counts, 0, err
	}
	dbs, names := a.backupParts(), []string{}
	if err = os.MkdirAll(filepath.Dir(path), 0o750); err != nil {
		return counts, 0, err
	}
	tmp, err := os.CreateTemp(filepath.Dir(path), ".backup-*")
	if err != nil {
		return counts, 0, err
	}
	defer os.Remove(tmp.Name())
	z := zip.NewWriter(tmp)
	// The fastest deflate: a whole database is tens of gigabytes of JSON, and the default level spends several times the
	// time for a file only a little smaller, the database held busy all the while.
	z.RegisterCompressor(zip.Deflate, func(w io.Writer) (io.WriteCloser, error) { return flate.NewWriter(w, flate.BestSpeed) })
	for _, part := range slices.Sorted(maps.Keys(parts)) {
		for _, name := range parts[part] {
			names = append(names, name)
			if err := backupCollection(ctx, z, dbs[part].Collection(name), counts); err != nil {
				return counts, 0, err
			}
		}
	}
	// Every upload, videos too: the records point at them, and a backup without them restores broken pictures.
	err = filepath.WalkDir(a.cfg.UploadDir, func(file string, d fs.DirEntry, err error) error {
		if errors.Is(err, fs.ErrNotExist) && file == a.cfg.UploadDir {
			return filepath.SkipDir // nothing uploaded yet
		}
		if err != nil || d.IsDir() || strings.HasPrefix(d.Name(), ".upload-") {
			return err
		}
		rel, err := filepath.Rel(a.cfg.UploadDir, file)
		if err != nil {
			return err
		}
		if a.zipUpload(z, filepath.ToSlash(rel)) != nil {
			counts["missingFiles"]++
		} else {
			counts["uploads"]++
		}
		return nil
	})
	if err != nil {
		return counts, 0, err
	}
	manifest, _ := json.MarshalIndent(backupManifest{Version: backupVersion, Database: a.cfg.Database, Collections: names, Databases: parts, Uploads: counts["uploads"], CreatedAt: time.Now().UTC(), Counts: counts}, "", "  ")
	w, err := z.Create("manifest.json")
	if err == nil {
		_, err = w.Write(manifest)
	}
	if err == nil {
		err = z.Close()
	}
	if err == nil {
		err = tmp.Close()
	}
	if err != nil {
		tmp.Close()
		return counts, 0, err
	}
	info, err := os.Stat(tmp.Name())
	if err != nil {
		return counts, 0, err
	}
	return counts, info.Size(), os.Rename(tmp.Name(), path)
}

// backupCollection writes one collection to the zip as <name>.jsonl, a document a line.
func backupCollection(ctx context.Context, z *zip.Writer, col *mongo.Collection, counts map[string]int64) error {
	w, err := z.Create(col.Name() + ".jsonl")
	if err != nil {
		return err
	}
	cur, err := col.Find(ctx, bson.M{})
	if err != nil {
		return err
	}
	defer cur.Close(ctx)
	for cur.Next(ctx) {
		doc, err := backupDoc(cur.Current)
		if err != nil {
			return err
		}
		line, err := bson.MarshalExtJSON(doc, true, false)
		if err != nil {
			return err
		}
		if _, err = w.Write(append(line, '\n')); err != nil {
			return err
		}
		counts[col.Name()]++
	}
	return cur.Err()
}

// zipUpload stores one file of UPLOAD_DIR in the zip as uploads/<rel>.
func (a *App) zipUpload(z *zip.Writer, rel string) error {
	f, err := a.openUpload(rel)
	if err != nil {
		return err
	}
	defer f.Close()
	// Uploads are mostly compressed already (PDF, JPEG, DOCX); storing them as-is is quicker.
	w, err := z.CreateHeader(&zip.FileHeader{Name: "uploads/" + rel, Method: zip.Store})
	if err != nil {
		return err
	}
	_, err = io.Copy(w, f)
	return err
}

// listBackups: GET /backups?limit=, every backup on the server, newest first (15 unless asked, up to 200).
func (a *App) listBackups(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	limit, good := listLimit(c, 200)
	if !good {
		return
	}
	cur, err := a.db.Collection("backups").Find(c.Request.Context(), bson.M{}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Backup{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d backups", len(rows)), "data": rows, "limit": limit})
}

// addBackup is POST /backups: a form with a file keeps that uploaded backup; anything else backs the whole
// database up now.
func (a *App) addBackup(c *gin.Context) {
	if strings.HasPrefix(c.ContentType(), "multipart/") {
		a.uploadBackup(c)
		return
	}
	a.createBackup(c)
}

// createBackup starts a backup of the whole database in the background; the list shows it as running until it is ready.
func (a *App) createBackup(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	ctx := c.Request.Context()
	if n, err := a.db.Collection("backups").CountDocuments(ctx, bson.M{"status": "running", "c_at": bson.M{"$gt": time.Now().Add(-30 * time.Minute)}}); err != nil || n > 0 {
		fail(c, 409, "A backup is already running; wait for it to finish")
		return
	}
	b := Backup{ID: uuid.NewString(), TenantID: tenant(c), Whole: true, Status: "running", Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID, ByName: actor(c).Name}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("backups").InsertOne(ctx, b); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "created backup", "backups", b.ID, "Backup of the whole database", nil, b)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.spawn("backup", func() {
		ctx, cancel := context.WithTimeout(context.Background(), time.Hour)
		defer cancel()
		a.runBackup(ctx, b)
	})
	ok(c, 202, "Backup of the whole database started. It appears as ready in a moment.", b)
}

func (a *App) findBackup(c *gin.Context) (Backup, bool) {
	var b Backup
	if err := a.db.Collection("backups").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id")}).Decode(&b); err != nil {
		dbError(c, err)
		return b, false
	}
	if b.Status != "ready" {
		fail(c, 409, "This backup is not ready")
		return b, false
	}
	return b, true
}

func (a *App) downloadBackup(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	b, found := a.findBackup(c)
	if !found {
		return
	}
	f, err := os.Open(a.backupPath(b))
	if err != nil {
		fail(c, 404, "The backup file is missing from storage")
		return
	}
	defer f.Close()
	what := "database"
	if !b.Whole {
		what = "company"
	}
	c.Header("Content-Type", "application/zip")
	c.Header("Content-Disposition", mime.FormatMediaType("attachment", map[string]string{"filename": "AnnexOne-" + what + "-backup-" + b.CreatedAt.In(time.FixedZone("IST", 19800)).Format("2006-01-02-1504") + ".zip"}))
	_, _ = io.Copy(c.Writer, f)
}

// uploadBackup adds a downloaded backup back to the list, for example on a new server: one of the whole database,
// or one company's from before.
func (a *App) uploadBackup(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	header, err := c.FormFile("file")
	if err != nil {
		fail(c, 400, "Choose an AnnexOne backup .zip file")
		return
	}
	src, err := header.Open()
	if err != nil {
		fail(c, 400, "The file could not be read")
		return
	}
	defer src.Close()
	b := Backup{ID: uuid.NewString(), TenantID: tenant(c), Whole: true, Status: "ready", Size: header.Size, Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID, ByName: actor(c).Name + " (uploaded)"}
	// Stored as a whole-database backup until its manifest says otherwise, then moved beside its company's.
	path := a.backupPath(b)
	if err = writeFile(path, src); err != nil {
		fail(c, 500, "The backup could not be stored")
		return
	}
	m, err := readManifest(path)
	if err == nil && m.Version == companyBackup {
		b.Whole, b.TenantID, b.Company = false, m.CompanyID, m.Company
		moved := a.backupPath(b)
		if m.CompanyID == "" || strings.ContainsAny(m.CompanyID, `/\.:`) {
			err = errors.New("no company")
		} else if err = os.MkdirAll(filepath.Dir(moved), 0o750); err == nil {
			err = os.Rename(path, moved)
		}
		if err == nil {
			path = moved
		}
	}
	if err != nil {
		_ = os.Remove(path)
		fail(c, 400, "This is not an AnnexOne backup")
		return
	}
	for k, v := range m.Counts {
		b.Counts[k] = v
	}
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.db.Collection("backups").InsertOne(ctx, b); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "uploaded backup", "backups", b.ID, "Backup from "+m.CreatedAt.Format(time.DateTime), nil, b)
	})
	if err != nil {
		_ = os.Remove(path)
		dbError(c, err)
		return
	}
	ok(c, 201, "Backup uploaded. You can restore it from the list.", b)
}

// readManifest reads a backup's manifest: a whole-database backup, or a company's from before.
func readManifest(path string) (backupManifest, error) {
	var m backupManifest
	z, err := zip.OpenReader(path)
	if err != nil {
		return m, err
	}
	defer z.Close()
	f, err := z.Open("manifest.json")
	if err != nil {
		return m, err
	}
	defer f.Close()
	if err = json.NewDecoder(io.LimitReader(f, 1<<20)).Decode(&m); err == nil && m.Version != backupVersion && m.Version != wholeBackup && m.Version != companyBackup {
		err = errors.New("unsupported backup version")
	}
	return m, err
}

// restoreBackup puts a backup back: a whole-database backup replaces every collection it holds, every company's;
// a company backup from before replaces that company's records, images and files. A safety backup of the whole
// database is taken first. Accounts keep their passwords, and M-Pins and the list of backups stay as they are.
// ponytail: not one transaction (restores can outgrow MongoDB's 60 s transaction limit); a failed restore is undone
// by restoring the safety backup.
func (a *App) restoreBackup(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	var in struct {
		Confirm string `json:"confirm"`
	}
	if c.ShouldBindJSON(&in) != nil || in.Confirm != "RESTORE" {
		fail(c, 400, "Type RESTORE to confirm")
		return
	}
	b, found := a.findBackup(c)
	if !found {
		return
	}
	path := a.backupPath(b)
	m, err := readManifest(path)
	if err != nil || (!b.Whole && m.CompanyID != b.TenantID) {
		fail(c, 400, "This backup cannot be read")
		return
	}
	ctx := c.Request.Context()
	safety := Backup{ID: uuid.NewString(), TenantID: tenant(c), Whole: true, Status: "running", Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID, ByName: "Before restore by " + actor(c).Name}
	if _, err = a.db.Collection("backups").InsertOne(ctx, safety); err != nil {
		dbError(c, err)
		return
	}
	if safety = a.runBackup(ctx, safety); safety.Status != "ready" {
		fail(c, 500, "The safety backup failed, so nothing was restored")
		return
	}
	var counts map[string]int
	var companies []string
	if b.Whole {
		counts, companies, err = a.restoreDatabase(ctx, path)
	} else {
		companies = []string{b.TenantID}
		counts, err = a.restoreFrom(ctx, b.TenantID, path)
	}
	if err != nil {
		log.Printf("restore of backup %s failed: %v", b.ID, err)
		fail(c, 500, "The restore stopped part-way. Restore the safety backup made just before it.")
		return
	}
	what := "the whole database"
	if !b.Whole {
		what = "company " + cmp.Or(m.Company, b.TenantID)
	}
	if err = a.auditChange(ctx, c, "restored backup", "backups", b.ID, fmt.Sprintf("Restored %s from the backup of %s; safety backup %s", what, m.CreatedAt.Format(time.DateTime), safety.ID), nil, counts); err != nil {
		log.Printf("restore audit failed: %v", err)
	}
	// A backup from before the bank account became a business detail has it in the print settings.
	a.moveBankToDetails(ctx)
	// One from before range groups has the products' own stock groups; they are copied into range groups once.
	a.rangeGroupsFromStock(ctx)
	a.productGroupsToRange(ctx)
	a.rangeGroupsNested(ctx)
	// Records from before phone keys come back without theirs (and the mark that all have them may come back too).
	a.phoneKeysReady.Store(false)
	if _, e := a.db.Collection("meta").DeleteOne(ctx, bson.M{"_id": phoneKeysMeta}); e == nil {
		a.spawn("phone keys", a.fillPhoneKeys)
	}
	if b.Whole {
		a.claimRoot(ctx)          // the root claim came back with the meta collection
		a.index.stale.Store(true) // the whole copy is rewritten, whatever mark of a sync the backup held
		a.spawn("search resync", a.syncSearchIndex)
	} else {
		tid := b.TenantID
		a.spawn("search resync", func() { a.resyncCompany(tid) })
	}
	// Every company restored reloads its pages; this one hears it from announce.
	for _, tid := range companies {
		if tid != tenant(c) {
			a.changed(tid, "all", "")
		}
	}
	ok(c, 200, "Backup restored. A safety backup of the database was saved first.", counts)
}

// backupSize refuses a zip that unpacks to more than this server accepts. Go's zip reader stops with an error at
// a file longer than it claims, so the sizes can be trusted.
func backupSize(z *zip.ReadCloser) error {
	var total uint64
	for _, f := range z.File {
		total += f.UncompressedSize64
		if total > maxBackupBytes || (strings.HasSuffix(f.Name, ".jsonl") && f.UncompressedSize64 > maxBackupDocs) {
			return errors.New("the backup unpacks to more than this server accepts")
		}
	}
	return nil
}

// restoreDatabase replaces every collection a whole backup holds with its documents, each in its own database, and
// writes back the uploads it carries; uploads here that the backup lacks stay. Accounts and links keep the password
// hash they have now (a backup holds none); one the backup brings back that is no longer here has none, and signs in
// after an emailed reset. It answers the companies in it.
func (a *App) restoreDatabase(ctx context.Context, path string) (map[string]int, []string, error) {
	m, err := readManifest(path)
	if err != nil {
		return nil, nil, err
	}
	z, err := zip.OpenReader(path)
	if err != nil {
		return nil, nil, err
	}
	defer z.Close()
	counts := map[string]int{}
	if err = backupSize(z); err != nil {
		return counts, nil, err
	}
	// A version 5 backup names each collection's database; one from before, the main database alone, goes where
	// each collection lives now (col). A collection of a part this server does not know is left out.
	dbs, home := a.backupParts(), map[string]*mongo.Database{}
	for part, list := range m.Databases {
		for _, name := range list {
			if dbs[part] != nil {
				home[name] = dbs[part]
			}
		}
	}
	names := []string{}
	for _, f := range z.File {
		if name, found := strings.CutSuffix(f.Name, ".jsonl"); found && !strings.Contains(name, "/") && validCollection(name) && !slices.Contains(notBackedUp, name) {
			if home[name] == nil && m.Databases == nil {
				home[name] = a.dbOf(name)
			}
			if home[name] != nil {
				names = append(names, name)
			}
		}
	}
	if !slices.Contains(names, "companies") || !slices.Contains(names, "users") {
		return counts, nil, errors.New("the backup holds no companies or accounts")
	}
	// An uploaded zip is untrusted: every upload path, in a record or of a file in it, must stay inside a company's
	// folder. Checked for every one before anything is replaced.
	for _, name := range fileCollections {
		if err = eachDoc(z, name, func(d bson.D) error {
			if rel, _ := docField(d, "path").(string); rel != "" {
				if tid, _ := docField(d, "tid").(string); !validUpload(tid, rel) {
					return errors.New("the backup holds an upload outside its company's folder")
				}
			}
			return nil
		}); err != nil && !errors.Is(err, os.ErrNotExist) {
			return counts, nil, err
		}
	}
	uploads := []*zip.File{}
	for _, f := range z.File {
		if rel, found := strings.CutPrefix(f.Name, "uploads/"); found && !strings.HasSuffix(rel, "/") {
			if tid, _, _ := strings.Cut(rel, "/"); uuid.Validate(tid) != nil || !validUpload(tid, rel) {
				return counts, nil, errors.New("the backup holds an upload outside its company's folder")
			}
			uploads = append(uploads, f)
		}
	}
	hashes := map[string]map[string]bson.D{}
	for _, name := range keptHashes {
		if hashes[name], err = a.passwordHashes(ctx, name); err != nil {
			return counts, nil, err
		}
	}
	// The root account, its company and the root claim as they are now: a backup from before root signed up would
	// otherwise take them away, and with them the only way back to Backups and the safety backup.
	keep := map[string][]bson.Raw{}
	if id := a.claimRoot(ctx); id != "" {
		var u User
		if raw, e := a.db.Collection("users").FindOne(ctx, bson.M{"_id": id}).Raw(); e == nil && bson.Unmarshal(raw, &u) == nil {
			keep["users"] = append(keep["users"], raw)
			if co, e := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": u.TenantID}).Raw(); e == nil {
				keep["companies"] = append(keep["companies"], co)
			}
		}
		if meta, e := a.db.Collection("meta").FindOne(ctx, bson.M{"_id": "root"}).Raw(); e == nil {
			keep["meta"] = append(keep["meta"], meta)
		}
	}
	companies := []string{}
	for _, name := range names {
		col := home[name].Collection(name)
		if _, err = col.DeleteMany(ctx, bson.M{}); err != nil {
			return counts, companies, err
		}
		batch := []any{}
		flush := func() error {
			if len(batch) == 0 {
				return nil
			}
			_, e := col.InsertMany(ctx, batch)
			batch = batch[:0]
			return e
		}
		err = eachDoc(z, name, func(d bson.D) error {
			if slices.Contains(keptHashes, name) {
				d = slices.DeleteFunc(d, secretKey) // a backup never sets a password or an M-Pin
				d = append(d, hashes[name][fmt.Sprint(docField(d, "_id"))]...)
			}
			if name == "companies" {
				companies = append(companies, fmt.Sprint(docField(d, "_id")))
			}
			counts[name]++
			if batch = append(batch, d); len(batch) == 500 {
				return flush()
			}
			return nil
		})
		if err == nil {
			err = flush()
		}
		if err != nil {
			return counts, companies, fmt.Errorf("%s: %w", name, err)
		}
	}
	for _, f := range uploads {
		src, e := f.Open()
		if e != nil {
			counts["missingFiles"]++
			continue
		}
		e = writeFile(a.uploadPath(strings.TrimPrefix(f.Name, "uploads/")), src)
		src.Close()
		if e != nil {
			return counts, companies, e
		}
		counts["uploads"]++
	}
	for name, docs := range keep {
		for _, doc := range docs {
			id := doc.Lookup("_id")
			if n, e := a.db.Collection(name).CountDocuments(ctx, bson.M{"_id": id}); e != nil {
				return counts, companies, e
			} else if n > 0 {
				continue // the backup brought it back
			}
			if _, e := a.db.Collection(name).InsertOne(ctx, doc); e != nil {
				return counts, companies, fmt.Errorf("keeping the root account: %w", e)
			}
			if tid, isText := id.StringValueOK(); isText && name == "companies" {
				companies = append(companies, tid)
			}
		}
	}
	// Each company's metals and metal stock follow its restored records.
	for _, tid := range companies {
		if err = a.restoredBooks(ctx, tid); err != nil {
			return counts, companies, err
		}
	}
	return counts, companies, nil
}

// validCollection: a collection name from an uploaded backup is plain letters, digits and _ only.
func validCollection(name string) bool {
	return name != "" && len(name) <= 60 && strings.IndexFunc(name, func(r rune) bool {
		return !(r == '_' || r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9')
	}) < 0
}

// passwordHashes reads the password and M-Pin fields of every document in a collection that has one, by its ID.
func (a *App) passwordHashes(ctx context.Context, name string) (map[string]bson.D, error) {
	has, project := bson.A{}, bson.M{}
	for _, k := range secretKeys {
		has, project[k] = append(has, bson.M{k: bson.M{"$exists": true}}), 1
	}
	cur, err := a.db.Collection(name).Find(ctx, bson.M{"$or": has}, options.Find().SetProjection(project))
	if err != nil {
		return nil, err
	}
	defer cur.Close(ctx)
	out := map[string]bson.D{}
	for cur.Next(ctx) {
		var d bson.D
		if err = bson.Unmarshal(cur.Current, &d); err != nil {
			return nil, err
		}
		out[fmt.Sprint(docField(d, "_id"))] = slices.DeleteFunc(d, func(e bson.E) bool { return !secretKey(e) })
	}
	return out, cur.Err()
}

// eachDoc reads one collection of a backup line by line, so a large one never sits in memory whole.
func eachDoc(z *zip.ReadCloser, name string, fn func(bson.D) error) error {
	f, err := z.Open(name + ".jsonl")
	if err != nil {
		return err
	}
	defer f.Close()
	scanner := bufio.NewScanner(f)
	scanner.Buffer(make([]byte, 1<<20), 64<<20)
	for scanner.Scan() {
		var d bson.D
		if err = bson.UnmarshalExtJSON(scanner.Bytes(), true, &d); err != nil {
			return err
		}
		if err = fn(d); err != nil {
			return err
		}
	}
	return scanner.Err()
}

// restoreFrom puts back one company's records, images, files and folders from a company backup made before
// backups held the whole database. Team accounts, business details and the activity log stay as they are.
func (a *App) restoreFrom(ctx context.Context, tid, path string) (map[string]int, error) {
	z, err := zip.OpenReader(path)
	if err != nil {
		return nil, err
	}
	defer z.Close()
	counts := map[string]int{}
	if err = backupSize(z); err != nil {
		return counts, err
	}
	uploads := []string{"images", "files", "folders"}
	names := append(slices.Clone(recordKinds), uploads...)
	all := map[string][]any{}
	for _, name := range names {
		if all[name], err = readDocs(z, name+".jsonl", tid); errors.Is(err, os.ErrNotExist) {
			all[name], err = []any{}, nil // a backup taken when the company had none of these
		}
		if err != nil {
			return counts, err
		}
		// An uploaded zip is untrusted: every upload path must stay inside this company's folder.
		for _, d := range all[name] {
			if rel, _ := docField(d.(bson.D), "path").(string); slices.Contains(uploads, name) && rel != "" && !validUpload(tid, rel) {
				return counts, errors.New("the backup holds an upload outside its company's folder")
			}
		}
	}
	for _, name := range names {
		docs, col := all[name], a.col(name)
		if _, err = col.DeleteMany(ctx, bson.M{"tid": tid}); err != nil {
			return counts, err
		}
		for i := 0; i < len(docs); i += 500 {
			if _, err = col.InsertMany(ctx, docs[i:min(i+500, len(docs))]); err != nil {
				return counts, err
			}
		}
		counts[name] = len(docs)
		for _, d := range docs {
			rel, _ := docField(d.(bson.D), "path").(string)
			if !slices.Contains(uploads, name) || rel == "" {
				continue
			}
			f, err := z.Open("uploads/" + rel)
			if err != nil {
				counts["missingFiles"]++
				continue
			}
			err = writeFile(a.uploadPath(rel), f)
			f.Close()
			if err != nil {
				return counts, err
			}
		}
	}
	return counts, a.restoredBooks(ctx, tid)
}

// restoredBooks keeps a company in step with its restored records: its metals, and its metal stock balances,
// which are the sum of its metal stock entries (stock checks move nothing).
func (a *App) restoredBooks(ctx context.Context, tid string) error {
	if err := a.restoredMetals(ctx, tid); err != nil {
		return err
	}
	cur, err := a.col("commodities").Aggregate(ctx, bson.A{
		bson.M{"$match": bson.M{"tid": tid, "dir": bson.M{"$ne": "check"}, "is_delete": bson.M{"$ne": true}}},
		bson.M{"$group": bson.M{"_id": "$c", "wt": bson.M{"$sum": bson.M{"$cond": bson.A{bson.M{"$eq": bson.A{"$dir", "out"}}, bson.M{"$multiply": bson.A{"$wt", -1}}, "$wt"}}}}},
	})
	if err != nil {
		return err
	}
	var sums []struct {
		Metal Metal `bson:"_id"`
		Wt    int64 `bson:"wt"`
	}
	if err = cur.All(ctx, &sums); err != nil {
		return err
	}
	set := bson.M{"fg": int64(0), "fs": int64(0), "fx": bson.M{}}
	for _, s := range sums {
		if s.Metal == "Gold" || s.Metal == "Silver" {
			set[fineField("", s.Metal)] = s.Wt
		} else if s.Metal != "" {
			set["fx"].(bson.M)[string(s.Metal)] = s.Wt
		}
	}
	_, err = a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, setFields(set))
	return err
}

// restoredMetals keeps the company's metals in step with restored records: a metal removed since the
// backup was taken comes back to the list (as precious, its type unknown).
func (a *App) restoredMetals(ctx context.Context, tid string) error {
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return err
	}
	used := []Metal{}
	for _, kind := range recordKinds {
		var some []Metal
		if err := a.col(kind).Distinct(ctx, "c", bson.M{"tid": tid, "c": bson.M{"$nin": bson.A{nil, ""}}}).Decode(&some); err != nil {
			return err
		}
		used = append(used, some...)
	}
	used = slices.Compact(slices.Sorted(slices.Values(used)))
	s := settingsOf(company)
	missing := false
	for _, m := range used {
		if !knownMetal(s, m) && validMetalName(string(m)) {
			s.Metals, missing = append(s.Metals, MetalSetting{Name: string(m), Type: "precious", Unit: "g", Decimals: s.WeightDecimals}), true
		}
	}
	if missing && len(s.Metals) <= 20 {
		if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, bson.M{"$set": bson.M{"set": s}}); err != nil {
			return err
		}
		company.Settings = &s
	}
	return nil
}

// readDocs reads one collection from a company backup, keeping only documents of this company.
func readDocs(z *zip.ReadCloser, name, tid string) ([]any, error) {
	docs := []any{}
	err := eachDoc(z, strings.TrimSuffix(name, ".jsonl"), func(d bson.D) error {
		if docField(d, "tid") == tid {
			docs = append(docs, d)
		}
		return nil
	})
	return docs, err
}

func docField(d bson.D, key string) any {
	for _, e := range d {
		if e.Key == key {
			return e.Value
		}
	}
	return nil
}

func (a *App) deleteBackup(c *gin.Context) {
	if !a.requireRoot(c) {
		return
	}
	var b Backup
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.db.Collection("backups").FindOneAndDelete(ctx, bson.M{"_id": c.Param("id"), "status": bson.M{"$ne": "running"}}).Decode(&b); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted backup", "backups", b.ID, "Backup of "+b.CreatedAt.Format(time.DateTime), b, nil)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	_ = os.Remove(a.backupPath(b))
	ok(c, 200, "Backup deleted", nil)
}

// autoBackups backs the whole database up once a day and keeps the newest seven automatic backups.
func (a *App) autoBackups() {
	time.Sleep(time.Minute)
	for {
		safely("automatic backups", a.backupDue)
		time.Sleep(time.Hour)
	}
}

// autoBackupLimit is how long an automatic backup of the whole database may take; autoBackupRetry how long the next try
// waits after one that did not finish.
const autoBackupLimit, autoBackupRetry = 8 * time.Hour, 6 * time.Hour

func (a *App) backupDue() {
	ctx, cancel := context.WithTimeout(context.Background(), autoBackupLimit)
	defer cancel()
	var last Backup
	err := a.db.Collection("backups").FindOne(ctx, bson.M{"auto": true, "all": true, "status": "ready"}, options.FindOne().SetSort(bson.D{{Key: "c_at", Value: -1}})).Decode(&last)
	if err == nil && time.Since(last.CreatedAt) < 24*time.Hour {
		return
	}
	// A run that failed, ran out of time or was cut off by a restart waits autoBackupRetry before the next: each reads the
	// whole database, and trying again every hour after one that cannot finish would keep it busy around the clock.
	var tried Backup
	if e := a.db.Collection("backups").FindOne(ctx, bson.M{"auto": true, "all": true}, options.FindOne().SetSort(bson.D{{Key: "c_at", Value: -1}})).Decode(&tried); e == nil && tried.Status != "ready" && time.Since(tried.CreatedAt) < autoBackupRetry {
		return
	}
	b := Backup{ID: uuid.NewString(), Whole: true, Status: "running", Auto: true, Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), ByName: "Automatic"}
	if _, err = a.db.Collection("backups").InsertOne(ctx, b); err != nil {
		log.Printf("automatic backup: %v", err)
		return
	}
	if b = a.runBackup(ctx, b); b.Status != "ready" {
		return
	}
	// The newest seven automatic backups stay; the daily company backups made before go once one of the whole
	// database is ready, as it holds them all.
	old := []Backup{}
	for _, kept := range []struct {
		filter bson.M
		skip   int64
	}{{bson.M{"auto": true, "all": true}, keepAutoBackups}, {bson.M{"auto": true, "all": bson.M{"$ne": true}}, 0}} {
		cur, err := a.db.Collection("backups").Find(ctx, kept.filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetSkip(kept.skip))
		if err != nil {
			continue
		}
		var rows []Backup
		_ = cur.All(ctx, &rows)
		old = append(old, rows...)
	}
	for _, o := range old {
		if _, err = a.db.Collection("backups").DeleteOne(ctx, bson.M{"_id": o.ID}); err == nil {
			_ = os.Remove(a.backupPath(o))
		}
	}
}
