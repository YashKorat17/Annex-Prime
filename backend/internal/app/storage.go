package app

import (
	"bytes"
	"cmp"
	"context"
	"errors"
	"fmt"
	"io"
	"log"
	"mime"
	"net/http"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Storage (/storage, /api/storage): company file, video and folder storage with sharing and per-plan or per-account
// capacity limits. Every company starts with 200 MB unless its plan or root gives it another limit; root accounts have
// unlimited storage.

const (
	defaultStorageMB       = 200
	maxStorageItems        = 10000
	maxSingleStorageUpload = 250 << 20
	maxStorageUploadSize   = 2 << 30
	storageUploadChunk     = 8 << 20
	maxOpenStorageUploads  = 30
)

// StorageItem is one folder or file in a company's storage.
type StorageItem struct {
	ID            string    `bson:"_id" json:"id"`
	TenantID      string    `bson:"tid" json:"-"`
	ParentID      string    `bson:"parent,omitempty" json:"parentId,omitempty"`
	Type          string    `bson:"type" json:"type"` // "folder" or "file"
	Name          string    `bson:"name" json:"name"`
	Mime          string    `bson:"mime,omitempty" json:"mime,omitempty"`
	Size          int64     `bson:"size,omitempty" json:"size"`
	Path          string    `bson:"path,omitempty" json:"-"`
	ThumbPath     string    `bson:"thumb,omitempty" json:"-"`
	MedPath       string    `bson:"med,omitempty" json:"-"`
	LowPath       string    `bson:"low,omitempty" json:"-"`
	HasThumb      bool      `bson:"-" json:"hasThumb,omitempty"`
	Qualities     []string  `bson:"-" json:"qualities,omitempty"`
	ShareToken    string    `bson:"share_tok,omitempty" json:"shareToken,omitempty"`
	CreatedBy     string    `bson:"c_by,omitempty" json:"createdBy,omitempty"`
	CreatedByName string    `bson:"c_by_name,omitempty" json:"createdByName,omitempty"`
	CreatedAt     time.Time `bson:"c_at" json:"createdAt"`
	UpdatedAt     time.Time `bson:"u_at" json:"updatedAt"`
	IsDelete      bool      `bson:"is_delete,omitempty" json:"-"`
}

// StorageUpload tracks a chunked file upload into Storage so large videos upload reliably in parts.
type StorageUpload struct {
	ID       string    `bson:"_id" json:"id"`
	TenantID string    `bson:"tid" json:"-"`
	By       string    `bson:"uid" json:"-"`
	ParentID string    `bson:"parent,omitempty" json:"-"`
	Name     string    `bson:"name" json:"-"`
	Mime     string    `bson:"mime,omitempty" json:"-"`
	Size     int64     `bson:"size" json:"size"`
	Got      int64     `bson:"got" json:"received"`
	Path     string    `bson:"path" json:"-"`
	At       time.Time `bson:"at" json:"-"`
}

func (a *App) storageRoutes(api *gin.RouterGroup) {
	s := api.Group("/storage")
	s.GET("", a.listStorage)
	s.POST("/folders", a.createStorageFolder)
	s.POST("/files", a.uploadStorageFile)
	s.POST("/uploads", a.rateLimit("storage-upload-new", 120, time.Hour), a.startStorageUpload)
	s.PUT("/uploads/:id", a.rateLimit("storage-upload-part", 1000, time.Minute), a.putStorageChunk)
	s.POST("/uploads/:id/finish", a.finishStorageUpload)
	s.DELETE("/uploads/:id", a.cancelStorageUpload)
	s.PATCH("/:id", a.updateStorageItem)
	s.GET("/:id", a.getStorageItem)
	s.DELETE("/:id", a.deleteStorageItem)
	s.GET("/:id/file", a.downloadStorageFile)
	s.POST("/:id/share", a.shareStorageItem)
}

// storageOwner returns the owner User for a company tid (its registered owner, or the company's owner user).
func (a *App) storageOwner(ctx context.Context, tid string) (User, error) {
	var co Company
	if err := a.readCompany(ctx, tid, &co); err != nil {
		return User{}, err
	}
	var u User
	if co.Owner != "" {
		err := a.db.Collection("users").FindOne(ctx, bson.M{"_id": co.Owner}).Decode(&u)
		return u, err
	}
	err := a.db.Collection("users").FindOne(ctx, bson.M{"tid": tid, "role": "owner"}).Decode(&u)
	return u, err
}

// storageQuota returns (usedBytes, limitBytes, unlimited, err) for company tid.
func (a *App) storageQuota(ctx context.Context, tid string) (int64, int64, bool, error) {
	owner, err := a.storageOwner(ctx, tid)
	if err != nil {
		return 0, defaultStorageMB << 20, false, err
	}
	var limitMB int
	switch {
	case owner.Root || owner.StorageMB < 0:
		limitMB = -1
	case owner.StorageMB > 0:
		limitMB = owner.StorageMB
	default:
		acc, err := a.accessFor(ctx, tid)
		if err == nil && acc.StorageMB != 0 {
			limitMB = acc.StorageMB
		} else {
			limitMB = defaultStorageMB
		}
	}
	unlimited := limitMB < 0
	var limitBytes int64 = -1
	if !unlimited {
		limitBytes = int64(limitMB) << 20
	}
	pipe := docdb.Pipeline{
		{{Key: "$match", Value: bson.M{"tid": tid, "type": "file", "is_delete": bson.M{"$ne": true}}}},
		{{Key: "$group", Value: bson.M{"_id": nil, "total": bson.M{"$sum": "$size"}}}},
	}
	cur, err := a.files.Collection("storage_items").Aggregate(ctx, pipe)
	if err != nil {
		return 0, limitBytes, unlimited, err
	}
	defer cur.Close(ctx)
	var used int64
	if cur.Next(ctx) {
		var row struct {
			Total int64 `bson:"total"`
		}
		if err := cur.Decode(&row); err == nil {
			used = row.Total
		}
	}
	return used, limitBytes, unlimited, nil
}

// storageBreadcrumbs builds the folder chain from root to parentID.
func (a *App) storageBreadcrumbs(ctx context.Context, tid, parentID string) ([]StorageItem, error) {
	var trail []StorageItem
	seen := map[string]bool{}
	curID := parentID
	for curID != "" && len(trail) < 32 {
		if seen[curID] {
			break
		}
		seen[curID] = true
		var folder StorageItem
		err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"_id": curID, "tid": tid, "type": "folder", "is_delete": bson.M{"$ne": true}}).Decode(&folder)
		if err != nil {
			if errors.Is(err, docdb.ErrNoDocuments) {
				break
			}
			return nil, err
		}
		trail = append(trail, folder)
		curID = folder.ParentID
	}
	slices.Reverse(trail)
	return trail, nil
}

// listStorage: GET /api/storage?parent=&q= lists items in a folder (or matching a search) plus quota usage.
func (a *App) listStorage(c *gin.Context) {
	ctx, tid := c.Request.Context(), tenant(c)
	parent := strings.TrimSpace(c.Query("parent"))
	q := strings.TrimSpace(c.Query("q"))
	filter := bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}}
	if q != "" {
		filter["name"] = bson.M{"$regex": q, "$options": "i"}
	} else if parent == "" {
		filter["parent"] = bson.M{"$in": []any{"", nil}}
	} else {
		filter["parent"] = parent
	}
	cur, err := a.files.Collection("storage_items").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "type", Value: -1}, {Key: "name", Value: 1}}).SetLimit(2000))
	if err != nil {
		dbError(c, err)
		return
	}
	items := []StorageItem{}
	if err := cur.All(ctx, &items); err != nil {
		dbError(c, err)
		return
	}
	for i := range items {
		fillStorageMeta(&items[i])
	}
	used, limit, unlimited, err := a.storageQuota(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	breadcrumbs, err := a.storageBreadcrumbs(ctx, tid, parent)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, fmt.Sprintf("%d items", len(items)), gin.H{
		"items":       items,
		"breadcrumbs": breadcrumbs,
		"usedBytes":   used,
		"limitBytes":  limit,
		"unlimited":   unlimited,
	})
}

func cleanStorageName(name string) string {
	name = strings.Join(strings.Fields(strings.TrimSpace(name)), " ")
	name = strings.Map(func(r rune) rune {
		if strings.ContainsRune(`/\:*?"<>|`, r) {
			return -1
		}
		return r
	}, name)
	return strings.TrimSpace(name)
}

// createStorageFolder: POST /api/storage/folders {parentId, name}.
func (a *App) createStorageFolder(c *gin.Context) {
	var in struct {
		ParentID string `json:"parentId"`
		Name     string `json:"name"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Send the folder name", err)
		return
	}
	name := cleanStorageName(in.Name)
	if n := utf8.RuneCountInString(name); n < 1 || n > 120 {
		fail(c, 400, "Enter a folder name (1–120 characters)")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	parentID := strings.TrimSpace(in.ParentID)
	if parentID != "" {
		n, err := a.files.Collection("storage_items").CountDocuments(ctx, bson.M{"_id": parentID, "tid": tid, "type": "folder", "is_delete": bson.M{"$ne": true}})
		if err != nil {
			dbError(c, err)
			return
		}
		if n == 0 {
			fail(c, 404, "Parent folder not found")
			return
		}
	}
	if total, err := a.files.Collection("storage_items").CountDocuments(ctx, bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}}); err != nil {
		dbError(c, err)
		return
	} else if total >= maxStorageItems {
		fail(c, 409, "Storage item limit reached")
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	u := actor(c)
	item := StorageItem{
		ID:            uuid.NewString(),
		TenantID:      tid,
		ParentID:      parentID,
		Type:          "folder",
		Name:          name,
		CreatedBy:     u.ID,
		CreatedByName: u.Name,
		CreatedAt:     now,
		UpdatedAt:     now,
	}
	if _, err := a.files.Collection("storage_items").InsertOne(ctx, item); err != nil {
		dbError(c, err)
		return
	}
	_ = a.auditChange(ctx, c, "created folder", "storage", item.ID, item.Name, nil, item)
	ok(c, 201, "Folder created", item)
}

// uploadStorageFile: POST /api/storage/files (multipart form: file, parentId).
func (a *App) uploadStorageFile(c *gin.Context) {
	ctx, tid := c.Request.Context(), tenant(c)
	// Reject quota/size overruns before streaming the request body when Content-Length is known.
	if cl := c.Request.ContentLength; cl > 0 {
		if cl > maxSingleStorageUpload+1<<20 {
			fail(c, 413, "Send large files using chunked upload (up to 2 GB)")
			return
		}
		used, limit, unlimited, err := a.storageQuota(ctx, tid)
		if err != nil {
			dbError(c, err)
			return
		}
		if !unlimited && used+cl > limit+(2<<20) {
			fail(c, 413, fmt.Sprintf("Storage limit reached (%d MB). Delete old files or ask root to increase your storage limit.", limit>>20))
			return
		}
	}
	fh, err := c.FormFile("file")
	if err != nil {
		fail(c, 400, "Choose a file to upload")
		return
	}
	if fh.Size <= 0 {
		fail(c, 400, "The file is empty")
		return
	}
	if fh.Size > maxSingleStorageUpload {
		fail(c, 413, "Send large files using chunked upload (up to 2 GB)")
		return
	}
	used, limit, unlimited, err := a.storageQuota(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	if !unlimited && used+fh.Size > limit {
		fail(c, 413, fmt.Sprintf("Storage limit reached (%d MB). Delete old files or ask root to increase your storage limit.", limit>>20))
		return
	}
	parentID := strings.TrimSpace(c.PostForm("parentId"))
	if parentID != "" {
		n, err := a.files.Collection("storage_items").CountDocuments(ctx, bson.M{"_id": parentID, "tid": tid, "type": "folder", "is_delete": bson.M{"$ne": true}})
		if err != nil {
			dbError(c, err)
			return
		}
		if n == 0 {
			fail(c, 404, "Parent folder not found")
			return
		}
	}
	name := cleanFileName(fh.Filename)
	if name == "" {
		name = "file"
	}
	ext := strings.ToLower(filepath.Ext(name))
	if len(ext) > 16 {
		ext = ""
	}
	mimeType := storageMimeType(name, fh.Header.Get("Content-Type"))
	src, err := fh.Open()
	if err != nil {
		fail(c, 400, "Could not read the uploaded file")
		return
	}
	defer src.Close()
	now := time.Now().UTC().Truncate(time.Millisecond)
	id := uuid.NewString()
	rel := uploadRel(tid, "storage", id, ext, now)
	if err := writeFile(a.uploadPath(rel), src); err != nil {
		fail(c, 500, "Could not save the file")
		return
	}
	var thumbRel string
	if strings.HasPrefix(mimeType, "image/") {
		if _, e := c.FormFile("thumb"); e == nil {
			if thumbData, _, thumbExt, good := formImage(c, "thumb", maxThumbBytes); good {
				tRel := uploadRel(tid, "storage", id+".thumb", thumbExt, now)
				if writeFile(a.uploadPath(tRel), bytes.NewReader(thumbData)) == nil {
					thumbRel = tRel
				}
			}
		}
	}
	u := actor(c)
	item := StorageItem{
		ID:            id,
		TenantID:      tid,
		ParentID:      parentID,
		Type:          "file",
		Name:          name,
		Mime:          mimeType,
		Size:          fh.Size,
		Path:          rel,
		ThumbPath:     thumbRel,
		CreatedBy:     u.ID,
		CreatedByName: u.Name,
		CreatedAt:     now,
		UpdatedAt:     now,
	}
	if _, err := a.files.Collection("storage_items").InsertOne(ctx, item); err != nil {
		_ = os.Remove(a.uploadPath(rel))
		if thumbRel != "" {
			_ = os.Remove(a.uploadPath(thumbRel))
		}
		dbError(c, err)
		return
	}
	if strings.HasPrefix(mimeType, "video/") {
		go a.transcodeStorageVideo(item.ID, tid, rel, now)
	}
	fillStorageMeta(&item)
	_ = a.auditChange(ctx, c, "uploaded file", "storage", item.ID, item.Name, nil, item)
	ok(c, 201, "File uploaded", item)
}

var storageExtMime = map[string]string{
	".mp4": "video/mp4", ".m4v": "video/mp4", ".mov": "video/quicktime", ".webm": "video/webm",
	".mkv": "video/x-matroska", ".avi": "video/x-msvideo", ".3gp": "video/3gpp", ".ts": "video/mp2t",
	".mp3": "audio/mpeg", ".m4a": "audio/mp4", ".wav": "audio/wav", ".ogg": "audio/ogg",
	".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".png": "image/png", ".webp": "image/webp", ".pdf": "application/pdf",
}

func storageMimeType(name, rawMime string) string {
	ext := strings.ToLower(filepath.Ext(name))
	if len(ext) > 16 {
		ext = ""
	}
	mimeType := strings.TrimSpace(rawMime)
	if mimeType == "" || mimeType == "application/octet-stream" {
		if guessed := storageExtMime[ext]; guessed != "" {
			mimeType = guessed
		} else if guessed := mime.TypeByExtension(ext); guessed != "" {
			mimeType = guessed
		} else {
			mimeType = "application/octet-stream"
		}
	}
	return mimeType
}

// startStorageUpload: POST /api/storage/uploads {name, size, mime, parentId} initializes a chunked storage upload.
func (a *App) startStorageUpload(c *gin.Context) {
	var in struct {
		Name     string `json:"name"`
		Mime     string `json:"mime"`
		ParentID string `json:"parentId"`
		Size     int64  `json:"size"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || in.Size < 1 {
		fail(c, 400, "Send the file's name and size")
		return
	}
	if in.Size > maxStorageUploadSize {
		fail(c, 413, "A single file can be up to 2 GB")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	used, limit, unlimited, err := a.storageQuota(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	if !unlimited && used+in.Size > limit {
		fail(c, 413, fmt.Sprintf("Storage limit reached (%d MB). Delete old files or ask root to increase your storage limit.", limit>>20))
		return
	}
	if total, err := a.files.Collection("storage_items").CountDocuments(ctx, bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}}); err != nil {
		dbError(c, err)
		return
	} else if total >= maxStorageItems {
		fail(c, 409, "Storage item limit reached")
		return
	}
	if n, err := a.files.Collection("storage_uploads").CountDocuments(ctx, bson.M{"tid": tid}); err != nil {
		dbError(c, err)
		return
	} else if n >= maxOpenStorageUploads {
		fail(c, 429, "Too many uploads are open; finish or cancel some first")
		return
	}
	parentID := strings.TrimSpace(in.ParentID)
	if parentID != "" {
		n, err := a.files.Collection("storage_items").CountDocuments(ctx, bson.M{"_id": parentID, "tid": tid, "type": "folder", "is_delete": bson.M{"$ne": true}})
		if err != nil {
			dbError(c, err)
			return
		}
		if n == 0 {
			fail(c, 404, "Parent folder not found")
			return
		}
	}
	name := cleanFileName(in.Name)
	if name == "" {
		name = "file"
	}
	u := StorageUpload{
		ID:       uuid.NewString(),
		TenantID: tid,
		By:       actor(c).ID,
		ParentID: parentID,
		Name:     name,
		Mime:     storageMimeType(name, in.Mime),
		Size:     in.Size,
		At:       time.Now().UTC().Truncate(time.Millisecond),
	}
	u.Path = path.Join(tid, "tmp", u.ID+".part")
	if err := os.MkdirAll(path.Dir(a.uploadPath(u.Path)), 0o750); err != nil {
		fail(c, 500, "Could not start the upload")
		return
	}
	f, err := os.OpenFile(a.uploadPath(u.Path), os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o640)
	if err != nil {
		fail(c, 500, "Could not start the upload")
		return
	}
	_ = f.Close()
	if _, err := a.files.Collection("storage_uploads").InsertOne(ctx, u); err != nil {
		_ = os.Remove(a.uploadPath(u.Path))
		dbError(c, err)
		return
	}
	ok(c, 201, "Upload started", gin.H{"id": u.ID, "chunk": storageUploadChunk})
}

func (a *App) ownStorageUpload(c *gin.Context, id string) (StorageUpload, bool) {
	var u StorageUpload
	err := a.files.Collection("storage_uploads").FindOne(c.Request.Context(), bson.M{"_id": id, "tid": tenant(c)}).Decode(&u)
	if err != nil {
		if errors.Is(err, docdb.ErrNoDocuments) {
			fail(c, 404, "This upload has ended; send the file again")
		} else {
			dbError(c, err)
		}
		return u, false
	}
	return u, true
}

// putStorageChunk: PUT /api/storage/uploads/:id?offset= receives one sequential chunk.
func (a *App) putStorageChunk(c *gin.Context) {
	u, found := a.ownStorageUpload(c, c.Param("id"))
	if !found {
		return
	}
	offset, err := strconv.ParseInt(c.Query("offset"), 10, 64)
	if err != nil || offset < 0 || offset > u.Size {
		fail(c, 400, "Invalid offset")
		return
	}
	if offset != u.Got {
		c.JSON(409, gin.H{"error": "Send the part from the byte received", "received": u.Got})
		return
	}
	want := min(int64(storageUploadChunk), u.Size-offset)
	f, err := os.OpenFile(a.uploadPath(u.Path), os.O_WRONLY, 0)
	if err != nil {
		fail(c, 404, "This upload has ended; send the file again")
		return
	}
	defer f.Close()
	if _, err = f.Seek(offset, io.SeekStart); err != nil {
		fail(c, 500, "The part could not be stored")
		return
	}
	n, err := io.Copy(f, io.LimitReader(c.Request.Body, want))
	if err != nil {
		fail(c, 400, "The part arrived incomplete; send it again")
		return
	}
	if n != want {
		fail(c, 400, "Send each part whole: "+strconv.FormatInt(want, 10)+" bytes from this offset")
		return
	}
	res, err := a.files.Collection("storage_uploads").UpdateOne(c.Request.Context(), bson.M{"_id": u.ID, "got": offset}, bson.M{"$set": bson.M{"got": offset + n}})
	if err != nil {
		dbError(c, err)
		return
	}
	got := offset + n
	if res.MatchedCount == 0 {
		var now StorageUpload
		_ = a.files.Collection("storage_uploads").FindOne(c.Request.Context(), bson.M{"_id": u.ID}).Decode(&now)
		got = now.Got
	}
	ok(c, 200, "Received", gin.H{"received": got, "size": u.Size})
}

// finishStorageUpload: POST /api/storage/uploads/:id/finish finalizes a chunked upload into Storage.
func (a *App) finishStorageUpload(c *gin.Context) {
	u, found := a.ownStorageUpload(c, c.Param("id"))
	if !found {
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	if u.Got != u.Size {
		fail(c, 409, "Upload is incomplete; send the remaining bytes first")
		return
	}
	used, limit, unlimited, err := a.storageQuota(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	if !unlimited && used+u.Size > limit {
		a.dropStorageUpload(context.WithoutCancel(ctx), u)
		fail(c, 413, fmt.Sprintf("Storage limit reached (%d MB). Delete old files or ask root to increase your storage limit.", limit>>20))
		return
	}
	ext := strings.ToLower(filepath.Ext(u.Name))
	if len(ext) > 16 {
		ext = ""
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	id := uuid.NewString()
	rel := uploadRel(tid, "storage", id, ext, now)
	dest := a.uploadPath(rel)
	if err := os.MkdirAll(filepath.Dir(dest), 0o750); err != nil {
		fail(c, 500, "Could not save the file")
		return
	}
	if err := os.Rename(a.uploadPath(u.Path), dest); err != nil {
		fail(c, 500, "Could not save the file")
		return
	}
	_, _ = a.files.Collection("storage_uploads").DeleteOne(ctx, bson.M{"_id": u.ID})

	var thumbRel string
	if strings.HasPrefix(u.Mime, "image/") {
		if _, e := c.FormFile("thumb"); e == nil {
			if thumbData, _, thumbExt, good := formImage(c, "thumb", maxThumbBytes); good {
				tRel := uploadRel(tid, "storage", id+".thumb", thumbExt, now)
				if writeFile(a.uploadPath(tRel), bytes.NewReader(thumbData)) == nil {
					thumbRel = tRel
				}
			}
		}
	}
	user := actor(c)
	item := StorageItem{
		ID:            id,
		TenantID:      tid,
		ParentID:      u.ParentID,
		Type:          "file",
		Name:          u.Name,
		Mime:          u.Mime,
		Size:          u.Size,
		Path:          rel,
		ThumbPath:     thumbRel,
		CreatedBy:     user.ID,
		CreatedByName: user.Name,
		CreatedAt:     now,
		UpdatedAt:     now,
	}
	if _, err := a.files.Collection("storage_items").InsertOne(ctx, item); err != nil {
		_ = os.Remove(dest)
		if thumbRel != "" {
			_ = os.Remove(a.uploadPath(thumbRel))
		}
		dbError(c, err)
		return
	}
	if strings.HasPrefix(u.Mime, "video/") {
		go a.transcodeStorageVideo(item.ID, tid, rel, now)
	}
	fillStorageMeta(&item)
	_ = a.auditChange(ctx, c, "uploaded file", "storage", item.ID, item.Name, nil, item)
	ok(c, 201, "File uploaded", item)
}

// cancelStorageUpload: DELETE /api/storage/uploads/:id removes an unfinished upload.
func (a *App) cancelStorageUpload(c *gin.Context) {
	u, found := a.ownStorageUpload(c, c.Param("id"))
	if !found {
		return
	}
	a.dropStorageUpload(c.Request.Context(), u)
	ok(c, 200, "Cancelled", nil)
}

func (a *App) dropStorageUpload(ctx context.Context, u StorageUpload) {
	if validUpload(u.TenantID, u.Path) {
		_ = os.Remove(a.uploadPath(u.Path))
	}
	_, _ = a.files.Collection("storage_uploads").DeleteOne(ctx, bson.M{"_id": u.ID})
}

// expireStorageUploads removes unfinished storage uploads older than uploadLife.
func (a *App) expireStorageUploads() {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
	defer cancel()
	var old []StorageUpload
	cur, err := a.files.Collection("storage_uploads").Find(ctx, bson.M{"at": bson.M{"$lt": time.Now().Add(-uploadLife)}}, options.Find().SetLimit(500))
	if err == nil {
		err = cur.All(ctx, &old)
	}
	if err != nil {
		log.Printf("storage upload clean-up: %v", err)
		return
	}
	for _, u := range old {
		a.dropStorageUpload(ctx, u)
	}
}

// updateStorageItem: PATCH /api/storage/:id {name?, parentId?} renames or moves a file or folder.
func (a *App) updateStorageItem(c *gin.Context) {
	var in struct {
		Name     *string `json:"name"`
		ParentID *string `json:"parentId"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid update", err)
		return
	}
	ctx, tid, id := c.Request.Context(), tenant(c), c.Param("id")
	var item StorageItem
	if err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}}).Decode(&item); err != nil {
		dbError(c, err)
		return
	}
	set := bson.M{"u_at": time.Now().UTC().Truncate(time.Millisecond)}
	unset := bson.M{}
	if in.Name != nil {
		name := cleanStorageName(*in.Name)
		if n := utf8.RuneCountInString(name); n < 1 || n > 200 {
			fail(c, 400, "Enter a valid name")
			return
		}
		set["name"] = name
		item.Name = name
	}
	if in.ParentID != nil {
		pid := strings.TrimSpace(*in.ParentID)
		if pid == id {
			fail(c, 400, "Cannot move a folder into itself")
			return
		}
		if pid != "" {
			trail, err := a.storageBreadcrumbs(ctx, tid, pid)
			if err != nil {
				dbError(c, err)
				return
			}
			if len(trail) == 0 || trail[len(trail)-1].ID != pid {
				fail(c, 404, "Destination folder not found")
				return
			}
			if item.Type == "folder" && slices.ContainsFunc(trail, func(f StorageItem) bool { return f.ID == id }) {
				fail(c, 400, "Cannot move a folder into its own subfolder")
				return
			}
			set["parent"] = pid
		} else {
			unset["parent"] = ""
		}
		item.ParentID = pid
	}
	upd := bson.M{"$set": set}
	if len(unset) > 0 {
		upd["$unset"] = unset
	}
	if _, err := a.files.Collection("storage_items").UpdateOne(ctx, bson.M{"_id": id, "tid": tid}, upd); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Updated", item)
}

// deleteStorageItem: DELETE /api/storage/:id deletes a file or recursively deletes a folder and its files.
func (a *App) deleteStorageItem(c *gin.Context) {
	ctx, tid, id := c.Request.Context(), tenant(c), c.Param("id")
	var root StorageItem
	if err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}}).Decode(&root); err != nil {
		dbError(c, err)
		return
	}
	ids := []string{root.ID}
	paths := []string{}
	addPaths := func(it StorageItem) {
		for _, p := range []string{it.Path, it.ThumbPath, it.MedPath, it.LowPath} {
			if p != "" {
				paths = append(paths, p)
			}
		}
	}
	addPaths(root)
	if root.Type == "folder" {
		queue := []string{root.ID}
		for len(queue) > 0 {
			cur, err := a.files.Collection("storage_items").Find(ctx, bson.M{"tid": tid, "parent": bson.M{"$in": queue}, "is_delete": bson.M{"$ne": true}})
			if err != nil {
				dbError(c, err)
				return
			}
			var children []StorageItem
			if err := cur.All(ctx, &children); err != nil {
				dbError(c, err)
				return
			}
			queue = nil
			for _, ch := range children {
				ids = append(ids, ch.ID)
				addPaths(ch)
				if ch.Type == "folder" {
					queue = append(queue, ch.ID)
				}
			}
		}
	}
	if _, err := a.files.Collection("storage_items").DeleteMany(ctx, bson.M{"_id": bson.M{"$in": ids}, "tid": tid}); err != nil {
		dbError(c, err)
		return
	}
	for _, rel := range paths {
		if validUpload(tid, rel) {
			_ = os.Remove(a.uploadPath(rel))
		}
	}
	_ = a.auditChange(ctx, c, "deleted storage item", "storage", root.ID, root.Name, root, nil)
	ok(c, 200, "Deleted", nil)
}

func fillStorageMeta(item *StorageItem) {
	if item.Type != "file" {
		return
	}
	item.HasThumb = item.ThumbPath != ""
	q := []string{"original"}
	if item.MedPath != "" {
		q = append(q, "medium")
	}
	if item.LowPath != "" || item.ThumbPath != "" {
		q = append(q, "low")
	}
	item.Qualities = q
}

var transcodingJobs sync.Map

// getStorageItem: GET /api/storage/:id returns one item's metadata and kicks off missing video transcoding.
func (a *App) getStorageItem(c *gin.Context) {
	ctx, tid, id := c.Request.Context(), tenant(c), c.Param("id")
	var item StorageItem
	if err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}}).Decode(&item); err != nil {
		dbError(c, err)
		return
	}
	if item.Type == "file" && strings.HasPrefix(item.Mime, "video/") && item.MedPath == "" && item.LowPath == "" {
		go a.transcodeStorageVideo(item.ID, tid, item.Path, item.CreatedAt)
	}
	fillStorageMeta(&item)
	ok(c, 200, "Item", item)
}

// transcodeStorageVideo creates medium (720p) and low (360p) MP4 copies in the background when ffmpeg is available.
func (a *App) transcodeStorageVideo(id, tid, rel string, now time.Time) {
	if _, busy := transcodingJobs.LoadOrStore(id, struct{}{}); busy {
		return
	}
	defer transcodingJobs.Delete(id)
	ffmpeg, err := exec.LookPath("ffmpeg")
	if err != nil {
		return
	}
	src := a.uploadPath(rel)
	run := func(suffix, scale, crf, abitrate string) string {
		dstRel := uploadRel(tid, "storage", id+suffix, ".mp4", now)
		dst := a.uploadPath(dstRel)
		_ = os.MkdirAll(filepath.Dir(dst), 0o755)
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Minute)
		defer cancel()
		cmd := exec.CommandContext(ctx, ffmpeg, "-y", "-i", src,
			"-vf", fmt.Sprintf("scale='trunc(min(%s,iw)/2)*2':-2", scale),
			"-pix_fmt", "yuv420p",
			"-c:v", "libx264", "-preset", "veryfast", "-crf", crf,
			"-c:a", "aac", "-b:a", abitrate, "-movflags", "+faststart", dst)
		if out, err := cmd.CombinedOutput(); err != nil {
			log.Printf("storage video transcode (%s, %s) failed: %v\n%s", id, suffix, err, string(out))
			_ = os.Remove(dst)
			return ""
		}
		return dstRel
	}
	medRel := run(".med", "1280", "28", "96k")
	lowRel := run(".low", "640", "32", "64k")
	if medRel == "" && lowRel == "" {
		return
	}
	set := bson.M{}
	if medRel != "" {
		set["med"] = medRel
	}
	if lowRel != "" {
		set["low"] = lowRel
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	_, _ = a.files.Collection("storage_items").UpdateOne(ctx, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}}, bson.M{"$set": set})
}

func (a *App) serveStorageFile(c *gin.Context, item StorageItem, inline bool, quality string) {
	if item.Type != "file" || !validUpload(item.TenantID, item.Path) {
		fail(c, 404, "File not found")
		return
	}
	rel, contentType := item.Path, item.Mime
	switch quality {
	case "low", "thumb":
		if item.ThumbPath != "" && validUpload(item.TenantID, item.ThumbPath) {
			rel, contentType = item.ThumbPath, "image/jpeg"
		} else if item.LowPath != "" && validUpload(item.TenantID, item.LowPath) {
			rel, contentType = item.LowPath, "video/mp4"
		}
	case "medium":
		if item.MedPath != "" && validUpload(item.TenantID, item.MedPath) {
			rel, contentType = item.MedPath, "video/mp4"
		}
	}
	f, err := a.openUpload(rel)
	if err != nil {
		fail(c, 404, "File not found on disk")
		return
	}
	defer f.Close()
	stat, err := f.Stat()
	if err != nil {
		fail(c, 404, "File not found")
		return
	}
	if contentType != "" {
		c.Header("Content-Type", contentType)
	}
	disp := "attachment"
	if inline {
		disp = "inline"
	}
	c.Header("Content-Disposition", fmt.Sprintf(`%s; filename="%s"`, disp, strings.ReplaceAll(item.Name, `"`, "")))
	c.Header("Accept-Ranges", "bytes")
	// Stream inline videos in bounded chunks so big files open fast and never stall a request for the whole file.
	if inline && strings.HasPrefix(contentType, "video/") {
		if rng := c.GetHeader("Range"); strings.HasPrefix(rng, "bytes=") {
			if start, end, openEnd, ok := parseByteRange(rng, stat.Size()); ok {
				chunkSize := int64(2 << 20)
				if quality == "low" {
					chunkSize = 1 << 20
				} else if quality == "medium" {
					chunkSize = 1536 << 10
				}
				if qChunk, err := strconv.ParseInt(c.Query("chunk"), 10, 64); err == nil && qChunk > 0 {
					chunkSize = min(max(qChunk, 128<<10), 4<<20)
				} else if start == 0 && openEnd {
					chunkSize = min(chunkSize, 512<<10)
				}
				if openEnd || end-start+1 > 4<<20 {
					end = min(stat.Size()-1, start+chunkSize-1)
				}
				if _, err := f.Seek(start, io.SeekStart); err == nil {
					length := end - start + 1
					c.Header("Content-Range", fmt.Sprintf("bytes %d-%d/%d", start, end, stat.Size()))
					c.Header("Content-Length", strconv.FormatInt(length, 10))
					c.Status(http.StatusPartialContent)
					_, _ = io.CopyN(c.Writer, f, length)
					return
				}
			}
		}
	}
	http.ServeContent(c.Writer, c.Request, item.Name, stat.ModTime(), f)
}

func parseByteRange(header string, size int64) (start, end int64, openEnd, ok bool) {
	spec := strings.TrimPrefix(header, "bytes=")
	if spec == "" || strings.Contains(spec, ",") {
		return 0, 0, false, false
	}
	sPart, ePart, found := strings.Cut(spec, "-")
	if !found || sPart == "" {
		return 0, 0, false, false
	}
	s, err := strconv.ParseInt(strings.TrimSpace(sPart), 10, 64)
	if err != nil || s < 0 || s >= size {
		return 0, 0, false, false
	}
	eStr := strings.TrimSpace(ePart)
	if eStr == "" {
		return s, size - 1, true, true
	}
	e, err := strconv.ParseInt(eStr, 10, 64)
	if err != nil || e < s {
		return 0, 0, false, false
	}
	return s, min(e, size-1), false, true
}

// downloadStorageFile: GET /api/storage/:id/file?inline=1&quality=original|medium|low streams or downloads a file.
func (a *App) downloadStorageFile(c *gin.Context) {
	ctx, tid, id := c.Request.Context(), tenant(c), c.Param("id")
	var item StorageItem
	if err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}}).Decode(&item); err != nil {
		dbError(c, err)
		return
	}
	a.serveStorageFile(c, item, c.Query("inline") == "1", cmp.Or(c.Query("quality"), c.Query("size")))
}

// shareStorageItem: POST /api/storage/:id/share {enabled: bool} toggles a public share link for a file or folder.
func (a *App) shareStorageItem(c *gin.Context) {
	var in struct {
		Enabled bool `json:"enabled"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid request", err)
		return
	}
	ctx, tid, id := c.Request.Context(), tenant(c), c.Param("id")
	var item StorageItem
	if err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}}).Decode(&item); err != nil {
		dbError(c, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	var upd bson.M
	if in.Enabled {
		if item.ShareToken == "" {
			item.ShareToken = newToken()
		}
		upd = bson.M{"$set": bson.M{"share_tok": item.ShareToken, "u_at": now}}
	} else {
		item.ShareToken = ""
		upd = bson.M{"$unset": bson.M{"share_tok": ""}, "$set": bson.M{"u_at": now}}
	}
	if _, err := a.files.Collection("storage_items").UpdateOne(ctx, bson.M{"_id": id, "tid": tid}, upd); err != nil {
		dbError(c, err)
		return
	}
	msg := "Sharing turned off"
	if in.Enabled {
		msg = "Share link ready"
	}
	ok(c, 200, msg, item)
}

// publicStorage: GET /api/public/storage/:token returns metadata (and direct children for shared folders).
func (a *App) publicStorage(c *gin.Context) {
	ctx, tok := c.Request.Context(), strings.TrimSpace(c.Param("token"))
	var item StorageItem
	err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"share_tok": tok, "is_delete": bson.M{"$ne": true}}).Decode(&item)
	if err != nil {
		if errors.Is(err, docdb.ErrNoDocuments) {
			fail(c, 404, "This shared item was not found or sharing was turned off")
		} else {
			dbError(c, err)
		}
		return
	}
	var children []StorageItem
	if item.Type == "folder" {
		cur, err := a.files.Collection("storage_items").Find(ctx, bson.M{"tid": item.TenantID, "parent": item.ID, "is_delete": bson.M{"$ne": true}}, options.Find().SetSort(bson.D{{Key: "type", Value: -1}, {Key: "name", Value: 1}}).SetLimit(500))
		if err != nil {
			dbError(c, err)
			return
		}
		_ = cur.All(ctx, &children)
	}
	var co Company
	_ = a.readCompany(ctx, item.TenantID, &co)
	ok(c, 200, "Shared item", gin.H{
		"item":     item,
		"children": children,
		"owner":    co.Name,
	})
}

// publicStorageFile: GET /api/public/storage/:token/file?item=&inline=1 downloads or streams a shared file.
func (a *App) publicStorageFile(c *gin.Context) {
	ctx, tok := c.Request.Context(), strings.TrimSpace(c.Param("token"))
	var root StorageItem
	if err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"share_tok": tok, "is_delete": bson.M{"$ne": true}}).Decode(&root); err != nil {
		fail(c, 404, "Shared file not found")
		return
	}
	target := root
	if sub := strings.TrimSpace(c.Query("item")); sub != "" && sub != root.ID {
		if root.Type != "folder" {
			fail(c, 404, "File not found")
			return
		}
		var child StorageItem
		if err := a.files.Collection("storage_items").FindOne(ctx, bson.M{"_id": sub, "tid": root.TenantID, "parent": root.ID, "type": "file", "is_delete": bson.M{"$ne": true}}).Decode(&child); err != nil {
			fail(c, 404, "File not found")
			return
		}
		target = child
	}
	a.serveStorageFile(c, target, c.Query("inline") == "1", cmp.Or(c.Query("quality"), c.Query("size")))
}
