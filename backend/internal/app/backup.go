package app

import (
	"archive/zip"
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"mime"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// A backup is a zip holding manifest.json, one <collection>.jsonl per collection (MongoDB
// canonical extended JSON, so dates survive) and uploads/<path> for each image and file except videos.
// Version 1 backups held image bytes in images.jsonl and files as files/<id>; they still restore.
const (
	maxBackupUpload = 1 << 30
	backupVersion   = 2
	keepAutoBackups = 7
	// What a backup may unpack to. An uploaded zip is untrusted: a few MB of zip can claim terabytes, and
	// its documents are read into memory, so one company could otherwise stop the server for all of them.
	maxBackupDocs  = 1 << 30
	maxBackupBytes = 8 << 30
)

// backupCollections are the company's documents, by the field that holds its ID. Links, web orders and
// care tickets are copied for safekeeping; a restore leaves them as they are, as it does the team.
var backupCollections = []struct{ name, key string }{{"companies", "_id"}, {"users", "tid"}, {"records", "tid"}, {"images", "tid"}, {"files", "tid"}, {"folders", "tid"}, {"audit", "tid"}, {"links", "tid"}, {"web_orders", "tid"}, {"tickets", "tid"}}

// backupDoc is what a backup keeps of one document: everything but password hashes. An administrator can
// download a backup, and a hash in it could be cracked offline to take over the owner's account. A
// restore keeps accounts as they are, so nothing needs them.
func backupDoc(raw bson.Raw) (any, error) {
	if _, err := raw.LookupErr("pwd_h"); err != nil {
		return raw, nil
	}
	var d bson.D
	if err := bson.Unmarshal(raw, &d); err != nil {
		return nil, err
	}
	return slices.DeleteFunc(d, func(e bson.E) bool { return e.Key == "pwd_h" }), nil
}

type backupManifest struct {
	Version   int              `json:"version"`
	CompanyID string           `json:"companyId"`
	Company   string           `json:"company"`
	CreatedAt time.Time        `json:"createdAt"`
	Counts    map[string]int64 `json:"counts"`
}

func (a *App) backupPath(tid, id string) string {
	return filepath.Join(a.cfg.BackupDir, tid, id+".zip")
}

// runBackup writes the zip for a backup document that is already saved as running.
func (a *App) runBackup(ctx context.Context, b Backup) Backup {
	counts, size, err := a.writeBackup(ctx, b.TenantID, a.backupPath(b.TenantID, b.ID))
	b.Status, b.Size, b.Counts = "ready", size, bson.M{}
	for k, v := range counts {
		b.Counts[k] = v
	}
	if err != nil {
		log.Printf("backup %s for company %s failed: %v", b.ID, b.TenantID, err)
		b.Status, b.Error = "failed", "The backup could not be written; see the API log"
	}
	if _, e := a.db.Collection("backups").ReplaceOne(context.Background(), bson.M{"_id": b.ID}, b); e != nil {
		log.Printf("backup %s: saving its status failed: %v", b.ID, e)
	}
	a.changed(b.TenantID, "backups", "")
	return b
}

func (a *App) writeBackup(ctx context.Context, tid, path string) (map[string]int64, int64, error) {
	counts := map[string]int64{}
	if err := os.MkdirAll(filepath.Dir(path), 0o750); err != nil {
		return counts, 0, err
	}
	tmp, err := os.CreateTemp(filepath.Dir(path), ".backup-*")
	if err != nil {
		return counts, 0, err
	}
	defer os.Remove(tmp.Name())
	z := zip.NewWriter(tmp)
	var company Company
	for _, col := range backupCollections {
		w, err := z.Create(col.name + ".jsonl")
		if err != nil {
			return counts, 0, err
		}
		cur, err := a.db.Collection(col.name).Find(ctx, bson.M{col.key: tid})
		if err != nil {
			return counts, 0, err
		}
		// Uploads go in after the collection's file: a new zip entry closes the one being written.
		uploads := []string{}
		for cur.Next(ctx) {
			doc, err := backupDoc(cur.Current)
			if err != nil {
				cur.Close(ctx)
				return counts, 0, err
			}
			line, err := bson.MarshalExtJSON(doc, true, false)
			if err != nil {
				cur.Close(ctx)
				return counts, 0, err
			}
			if _, err = w.Write(append(line, '\n')); err != nil {
				cur.Close(ctx)
				return counts, 0, err
			}
			if col.name == "companies" {
				_ = bson.Unmarshal(cur.Current, &company)
			}
			if col.name == "files" || col.name == "images" {
				rel, _ := cur.Current.Lookup("path").StringValueOK()
				// ponytail: videos stay in UPLOAD_DIR only, or seven daily zips would each hold
				// another copy of them; a move to a new server copies that folder by hand.
				if kind, _ := cur.Current.Lookup("type").StringValueOK(); !strings.HasPrefix(kind, "video/") {
					uploads = append(uploads, rel)
				}
			}
			counts[col.name]++
		}
		if err = cur.Err(); err != nil {
			cur.Close(ctx)
			return counts, 0, err
		}
		cur.Close(ctx)
		for _, rel := range uploads {
			if a.zipUpload(z, rel) != nil {
				counts["missingFiles"]++
			}
		}
	}
	manifest, _ := json.MarshalIndent(backupManifest{Version: backupVersion, CompanyID: tid, Company: company.Name, CreatedAt: time.Now().UTC(), Counts: counts}, "", "  ")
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

func (a *App) listBackups(c *gin.Context) {
	if !requireOwner(c) {
		return
	}
	cur, err := a.db.Collection("backups").Find(c.Request.Context(), bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(200))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Backup{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d backups", len(rows)), "data": rows})
}

// createBackup starts a backup in the background; the list shows it as running until it is ready.
func (a *App) createBackup(c *gin.Context) {
	if !requireOwner(c) {
		return
	}
	ctx := c.Request.Context()
	if n, err := a.db.Collection("backups").CountDocuments(ctx, bson.M{"tid": tenant(c), "status": "running", "c_at": bson.M{"$gt": time.Now().Add(-30 * time.Minute)}}); err != nil || n > 0 {
		fail(c, 409, "A backup is already running; wait for it to finish")
		return
	}
	b := Backup{ID: uuid.NewString(), TenantID: tenant(c), Status: "running", Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID, ByName: actor(c).Name}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("backups").InsertOne(ctx, b); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "created backup", "backups", b.ID, "Backup of all data and files", nil, b)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.spawn("backup", func() {
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Minute)
		defer cancel()
		a.runBackup(ctx, b)
	})
	ok(c, 202, "Backup started. It appears as ready in a moment.", b)
}

func (a *App) findBackup(c *gin.Context) (Backup, bool) {
	var b Backup
	if err := a.db.Collection("backups").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&b); err != nil {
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
	if !requireOwner(c) {
		return
	}
	b, found := a.findBackup(c)
	if !found {
		return
	}
	f, err := os.Open(a.backupPath(b.TenantID, b.ID))
	if err != nil {
		fail(c, 404, "The backup file is missing from storage")
		return
	}
	defer f.Close()
	c.Header("Content-Type", "application/zip")
	c.Header("Content-Disposition", mime.FormatMediaType("attachment", map[string]string{"filename": "AnnexPrime-backup-" + b.CreatedAt.In(time.FixedZone("IST", 19800)).Format("2006-01-02-1504") + ".zip"}))
	_, _ = io.Copy(c.Writer, f)
}

// uploadBackup adds a downloaded backup of this company back to the list, for example on a new server.
func (a *App) uploadBackup(c *gin.Context) {
	if !requireOwner(c) {
		return
	}
	header, err := c.FormFile("file")
	if err != nil {
		fail(c, 400, "Choose an AnnexPrime backup .zip file")
		return
	}
	src, err := header.Open()
	if err != nil {
		fail(c, 400, "The file could not be read")
		return
	}
	defer src.Close()
	b := Backup{ID: uuid.NewString(), TenantID: tenant(c), Status: "ready", Size: header.Size, Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID, ByName: actor(c).Name + " (uploaded)"}
	path := a.backupPath(b.TenantID, b.ID)
	if err = writeFile(path, src); err != nil {
		fail(c, 500, "The backup could not be stored")
		return
	}
	m, err := readManifest(path)
	if err != nil || m.CompanyID != b.TenantID {
		_ = os.Remove(path)
		fail(c, 400, "This is not an AnnexPrime backup of this company")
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
	if err = json.NewDecoder(io.LimitReader(f, 1<<20)).Decode(&m); err == nil && (m.Version < 1 || m.Version > backupVersion) {
		err = errors.New("unsupported backup version")
	}
	return m, err
}

// restoreBackup replaces the company's records, images and files with a backup's. A safety backup
// of the current data is taken first. Team accounts, business details and the activity log are kept.
// ponytail: not one transaction (restores can outgrow MongoDB's 60 s transaction limit); a failed
// restore is undone by restoring the safety backup.
func (a *App) restoreBackup(c *gin.Context) {
	if actor(c).Role != "owner" {
		fail(c, 403, "Only the company owner can restore a backup")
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
	path := a.backupPath(b.TenantID, b.ID)
	m, err := readManifest(path)
	if err != nil || m.CompanyID != tenant(c) {
		fail(c, 400, "This backup cannot be read or belongs to another company")
		return
	}
	ctx := c.Request.Context()
	safety := Backup{ID: uuid.NewString(), TenantID: tenant(c), Status: "running", Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID, ByName: "Before restore by " + actor(c).Name}
	if _, err = a.db.Collection("backups").InsertOne(ctx, safety); err != nil {
		dbError(c, err)
		return
	}
	if safety = a.runBackup(ctx, safety); safety.Status != "ready" {
		fail(c, 500, "The safety backup failed, so nothing was restored")
		return
	}
	counts, err := a.restoreFrom(ctx, tenant(c), path)
	if err != nil {
		log.Printf("restore of backup %s failed: %v", b.ID, err)
		fail(c, 500, "The restore stopped part-way. Restore the safety backup made just before it.")
		return
	}
	if err = a.auditChange(ctx, c, "restored backup", "backups", b.ID, fmt.Sprintf("Restored the backup of %s; safety backup %s", m.CreatedAt.Format(time.DateTime), safety.ID), nil, counts); err != nil {
		log.Printf("restore audit failed: %v", err)
	}
	a.spawn("search resync", a.syncSearchIndex)
	ok(c, 200, "Backup restored. A safety backup of the earlier data was saved first.", counts)
}

func (a *App) restoreFrom(ctx context.Context, tid, path string) (map[string]int, error) {
	z, err := zip.OpenReader(path)
	if err != nil {
		return nil, err
	}
	defer z.Close()
	counts := map[string]int{}
	// The sizes in a zip can be trusted: Go's reader stops with an error at a file longer than it claims.
	var total uint64
	for _, f := range z.File {
		total += f.UncompressedSize64
		if total > maxBackupBytes || (strings.HasSuffix(f.Name, ".jsonl") && f.UncompressedSize64 > maxBackupDocs) {
			return counts, errors.New("the backup unpacks to more than this server accepts")
		}
	}
	names := []string{"records", "images", "files", "folders"}
	all := map[string][]any{}
	for _, name := range names {
		if all[name], err = readDocs(z, name+".jsonl", tid); name == "folders" && errors.Is(err, os.ErrNotExist) {
			all[name], err = []any{}, nil // backups from before folders: every file goes to the top
		}
		if err != nil {
			return counts, err
		}
		// An uploaded zip is untrusted: every upload path must stay inside this company's folder.
		for _, d := range all[name] {
			if rel, _ := docField(d.(bson.D), "path").(string); name != "records" && rel != "" && !validUpload(tid, rel) {
				return counts, errors.New("the backup holds an upload outside its company's folder")
			}
		}
	}
	for _, name := range names {
		docs, col := all[name], a.db.Collection(name)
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
			if name == "records" || rel == "" {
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
	// Version 1 backups: image bytes in images.jsonl and files as files/<id>.
	if err = a.moveUploads(ctx, tid, func(_, id string) (io.ReadCloser, error) { return z.Open("files/" + id) }); err != nil {
		return counts, err
	}
	if err = a.upgradeRecords(ctx, tid); err != nil {
		return counts, err
	}
	if err = a.restoredMetals(ctx, tid); err != nil {
		return counts, err
	}
	// Metal stock balances belong to the restored metal entries.
	cur, aggErr := a.db.Collection("records").Aggregate(ctx, bson.A{
		bson.M{"$match": bson.M{"tid": tid, "kind": "commodities", "dir": bson.M{"$ne": "check"}, "is_delete": bson.M{"$ne": true}}},
		bson.M{"$group": bson.M{"_id": "$c", "wt": bson.M{"$sum": bson.M{"$cond": bson.A{bson.M{"$eq": bson.A{"$dir", "out"}}, bson.M{"$multiply": bson.A{"$wt", -1}}, "$wt"}}}}},
	})
	if aggErr != nil {
		return counts, aggErr
	}
	var sums []struct {
		Metal Metal `bson:"_id"`
		Wt    int64 `bson:"wt"`
	}
	if err = cur.All(ctx, &sums); err != nil {
		return counts, err
	}
	// Metal stock is the sum of its entries; stock checks move nothing.
	set := bson.M{"fg": int64(0), "fs": int64(0), "fx": bson.M{}}
	for _, s := range sums {
		if s.Metal == "Gold" || s.Metal == "Silver" {
			set[fineField("", s.Metal)] = s.Wt
		} else if s.Metal != "" {
			set["fx"].(bson.M)[string(s.Metal)] = s.Wt
		}
	}
	_, err = a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, bson.M{"$set": set})
	return counts, err
}

// restoredMetals keeps the company's metals in step with restored records: a metal removed since the
// backup was taken comes back to the list (as precious, its type unknown), and old records get their
// metal split (upgradeMetals).
func (a *App) restoredMetals(ctx context.Context, tid string) error {
	var company Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}).Decode(&company); err != nil {
		return err
	}
	var used []Metal
	if err := a.db.Collection("records").Distinct(ctx, "c", bson.M{"tid": tid, "c": bson.M{"$nin": bson.A{nil, ""}}}).Decode(&used); err != nil {
		return err
	}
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
	return a.upgradeMetals(ctx, company)
}

// readDocs reads one collection from a backup, keeping only documents of this company.
func readDocs(z *zip.ReadCloser, name, tid string) ([]any, error) {
	f, err := z.Open(name)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	docs := []any{}
	scanner := bufio.NewScanner(f)
	scanner.Buffer(make([]byte, 1<<20), 64<<20)
	for scanner.Scan() {
		var d bson.D
		if err = bson.UnmarshalExtJSON(scanner.Bytes(), true, &d); err != nil {
			return nil, err
		}
		if tid == "" || docField(d, "tid") == tid {
			docs = append(docs, d)
		}
	}
	return docs, scanner.Err()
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
	if !requireOwner(c) {
		return
	}
	var b Backup
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.db.Collection("backups").FindOneAndDelete(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c), "status": bson.M{"$ne": "running"}}).Decode(&b); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted backup", "backups", b.ID, "Backup of "+b.CreatedAt.Format(time.DateTime), b, nil)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	_ = os.Remove(a.backupPath(b.TenantID, b.ID))
	ok(c, 200, "Backup deleted", nil)
}

// autoBackups backs up every company once a day and keeps its newest seven automatic backups.
func (a *App) autoBackups() {
	time.Sleep(time.Minute)
	for {
		safely("automatic backups", a.backupDue)
		time.Sleep(time.Hour)
	}
}
func (a *App) backupDue() {
	ctx, cancel := context.WithTimeout(context.Background(), time.Hour)
	defer cancel()
	ids, err := a.db.Collection("companies").Distinct(ctx, "_id", bson.M{}).Raw()
	if err != nil {
		log.Printf("automatic backups: %v", err)
		return
	}
	values, _ := ids.Values()
	for _, v := range values {
		tid := v.StringValue()
		var last Backup
		err := a.db.Collection("backups").FindOne(ctx, bson.M{"tid": tid, "auto": true, "status": "ready"}, options.FindOne().SetSort(bson.D{{Key: "c_at", Value: -1}})).Decode(&last)
		if err == nil && time.Since(last.CreatedAt) < 24*time.Hour {
			continue
		}
		b := Backup{ID: uuid.NewString(), TenantID: tid, Status: "running", Auto: true, Counts: bson.M{}, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), ByName: "Automatic"}
		if _, err = a.db.Collection("backups").InsertOne(ctx, b); err != nil {
			log.Printf("automatic backup for %s: %v", tid, err)
			continue
		}
		a.runBackup(ctx, b)
		cur, err := a.db.Collection("backups").Find(ctx, bson.M{"tid": tid, "auto": true}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetSkip(keepAutoBackups))
		if err != nil {
			continue
		}
		var old []Backup
		_ = cur.All(ctx, &old)
		for _, o := range old {
			if _, err = a.db.Collection("backups").DeleteOne(ctx, bson.M{"_id": o.ID}); err == nil {
				_ = os.Remove(a.backupPath(o.TenantID, o.ID))
			}
		}
	}
}
