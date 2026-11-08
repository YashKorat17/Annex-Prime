package app

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"log"
	"mime"
	"net/http"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"time"
	"unicode"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

const (
	maxFileBytes  = 25 << 20
	maxVideoBytes = 2 << 30
)

// fileTypes are the documents people may upload, by extension. Anything that a browser
// could run as a page (HTML, SVG, scripts) is refused. MOV is the same container as MP4,
// and browsers play it under the MP4 type.
var fileTypes = map[string]string{
	".mp4": "video/mp4", ".m4v": "video/mp4", ".mov": "video/mp4", ".webm": "video/webm",
	".pdf": "application/pdf", ".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".png": "image/png", ".webp": "image/webp", ".gif": "image/gif",
	".txt": "text/plain; charset=utf-8", ".csv": "text/csv; charset=utf-8", ".doc": "application/msword", ".xls": "application/vnd.ms-excel",
	".docx": "application/vnd.openxmlformats-officedocument.wordprocessingml.document", ".xlsx": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", ".zip": "application/zip",
}

// Every upload is stored under UPLOAD_DIR as <company>/<use>/<year>/<month>/<id><ext>, where use is
// products or signatures for images and files for documents. Records keep that relative path.
func uploadRel(tid, use, id, ext string, at time.Time) string {
	return path.Join(tid, use, at.UTC().Format("2006"), at.UTC().Format("01"), id+ext)
}
func (a *App) uploadPath(rel string) string {
	return filepath.Join(a.cfg.UploadDir, filepath.FromSlash(rel))
}

// validUpload: a stored path stays inside its company's folder. Paths in an uploaded backup are untrusted.
// Windows also reads a backslash as a folder and a colon as a drive or stream, so "<company>/..\<another company>/x"
// would pass the checks that only know about forward slashes and open another company's file.
func validUpload(tid, rel string) bool {
	return tid != "" && strings.HasPrefix(rel, tid+"/") && !strings.ContainsAny(rel, `\:`) && path.Clean(rel) == rel && filepath.IsLocal(filepath.FromSlash(rel))
}

// openUpload opens a stored upload; a record without a path (bytes lost before a move) has none.
func (a *App) openUpload(rel string) (*os.File, error) {
	if rel == "" {
		return nil, os.ErrNotExist
	}
	return os.Open(a.uploadPath(rel))
}

// cleanFileName keeps the visible name of an upload without folders or control characters.
func cleanFileName(name string) string {
	name = strings.Map(func(r rune) rune {
		if unicode.IsControl(r) || strings.ContainsRune(`/\:*?"<>|`, r) {
			return -1
		}
		return r
	}, filepath.Base(strings.ReplaceAll(name, `\`, "/")))
	if len(name) > 200 {
		ext := filepath.Ext(name)
		name = name[:200-len(ext)] + ext
	}
	return strings.TrimSpace(name)
}

// Files and folders are one API, /files: POST takes a file as a form (file, folder) or makes a folder from
// {type: "folder", name, parent}; PATCH /files/:id moves a file ({parent}) or renames and moves a folder ({name,
// parent}); DELETE /files/:id removes either. IDs are UUIDs, so one names a file or a folder, never both.

// addFile uploads a file, or makes a folder when the body is JSON.
func (a *App) addFile(c *gin.Context) {
	if strings.HasPrefix(c.ContentType(), "multipart/") {
		a.uploadFile(c)
		return
	}
	a.saveFolder(c, "")
}

// isFolder says whether an ID names one of the company's folders.
func (a *App) isFolder(c *gin.Context, id string) (bool, error) {
	n, err := a.db.Collection("folders").CountDocuments(c.Request.Context(), bson.M{"_id": id, "tid": tenant(c)}, options.Count().SetLimit(1))
	return n > 0, err
}

// changeFile moves a file, or renames and moves a folder.
func (a *App) changeFile(c *gin.Context) {
	folder, err := a.isFolder(c, c.Param("id"))
	switch {
	case err != nil:
		dbError(c, err)
	case folder:
		a.saveFolder(c, c.Param("id"))
	default:
		a.moveFile(c)
	}
}

// removeFile deletes a file or a folder.
func (a *App) removeFile(c *gin.Context) {
	folder, err := a.isFolder(c, c.Param("id"))
	switch {
	case err != nil:
		dbError(c, err)
	case folder:
		a.deleteFolder(c)
	default:
		a.deleteFile(c)
	}
}

// listFiles sends the newest files (limit, up to 1,000) and every folder; the page shows one folder at a time and searches them all.
func (a *App) listFiles(c *gin.Context) {
	limit, good := listLimit(c, 1000)
	if !good {
		return
	}
	cur, err := a.db.Collection("files").Find(c.Request.Context(), bson.M{"tid": tenant(c), "is_delete": bson.M{"$ne": true}}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []File{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	// A file names who uploaded it by their user ID; the name is read here.
	by := []string{}
	for _, f := range rows {
		by = append(by, f.CreatedBy)
	}
	names := a.lookup(c.Request.Context(), "users", "name", bson.M{}, by)
	for i := range rows {
		rows[i].ByName = names[rows[i].CreatedBy]
	}
	folders, err := a.folders(c.Request.Context(), tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d files", len(rows)), "data": rows, "folders": folders, "limit": limit})
}

// folders are all of a company's folders, by name.
func (a *App) folders(ctx context.Context, tid string) ([]Folder, error) {
	cur, err := a.db.Collection("folders").Find(ctx, bson.M{"tid": tid}, options.Find().SetSort(bson.D{{Key: "name", Value: 1}}).SetLimit(5000))
	if err != nil {
		return nil, err
	}
	rows := []Folder{}
	err = cur.All(ctx, &rows)
	return rows, err
}

// findFolder checks that a folder exists, and fills f when given; blank is the top of Files.
func (a *App) findFolder(ctx context.Context, tid, id string, f *Folder) error {
	if id == "" {
		return nil
	}
	var found Folder
	if err := a.db.Collection("folders").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&found); err != nil {
		if errors.Is(err, mongo.ErrNoDocuments) {
			return businessError("This folder no longer exists")
		}
		return err
	}
	if f != nil {
		*f = found
	}
	return nil
}

// saveFolder creates a folder (no id) or renames and moves one. Names are unique inside their folder,
// and a folder cannot go inside itself or a folder within it.
func (a *App) saveFolder(c *gin.Context, id string) {
	if !requireWrite(c, "files") {
		return
	}
	var in struct {
		Type   string `json:"type"`
		Name   string `json:"name"`
		Parent string `json:"parent"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid folder", err)
		return
	}
	if id == "" && in.Type != "folder" {
		fail(c, 400, `Upload a file as a form, or send {"type": "folder", "name"} to make a folder`)
		return
	}
	// Refused rather than cleaned like an uploaded file's name, which would turn "2026/27" into "27".
	if in.Name = strings.TrimSpace(in.Name); in.Name == "" || in.Name == "." || in.Name == ".." || len(in.Name) > 100 || in.Name != cleanFileName(in.Name) {
		fail(c, 400, `Folder name: 1–100 characters, without / \ : * ? " < > |`)
		return
	}
	var saved Folder
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		all, e := a.folders(ctx, tenant(c))
		if e != nil {
			return e
		}
		parents := map[string]string{}
		for _, f := range all {
			parents[f.ID] = f.Parent
			if f.ID == id {
				saved = f
			}
		}
		if _, known := parents[in.Parent]; in.Parent != "" && !known {
			return businessError("The folder to put it in no longer exists")
		}
		if id != "" && saved.ID == "" {
			return businessError("This folder no longer exists")
		}
		// Counted, so two moves at once that looped a pair of folders cannot keep this walking.
		for p, n := in.Parent, 0; id != "" && p != "" && n <= len(all); p, n = parents[p], n+1 {
			if p == id {
				return businessError("A folder cannot go inside itself")
			}
		}
		for _, f := range all {
			if f.ID != id && f.Parent == in.Parent && strings.EqualFold(f.Name, in.Name) {
				return businessError("A folder named " + f.Name + " is already there")
			}
		}
		if id == "" {
			saved = Folder{ID: uuid.NewString(), TenantID: tenant(c), Name: in.Name, Parent: in.Parent, CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID}
			if _, e = a.db.Collection("folders").InsertOne(ctx, saved); e != nil {
				return e
			}
			return a.auditChange(ctx, c, "created folder", "folders", saved.ID, saved.Name, nil, saved)
		}
		before := saved
		saved.Name, saved.Parent = in.Name, in.Parent
		if _, e = a.db.Collection("folders").UpdateOne(ctx, bson.M{"_id": id, "tid": tenant(c)}, bson.M{"$set": bson.M{"name": saved.Name, "par": saved.Parent}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated folder", "folders", saved.ID, saved.Name, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Folder "+saved.Name+" saved", saved)
}

// deleteFolder removes a folder and hands what it held, files and folders, to the folder around it,
// so nothing is lost or hidden.
func (a *App) deleteFolder(c *gin.Context) {
	if !requireWrite(c, "files") {
		return
	}
	var f Folder
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.findFolder(ctx, tenant(c), c.Param("id"), &f); e != nil {
			return e
		}
		if _, e := a.db.Collection("files").UpdateMany(ctx, bson.M{"tid": tenant(c), "fld": f.ID}, bson.M{"$set": bson.M{"fld": f.Parent}}); e != nil {
			return e
		}
		if _, e := a.db.Collection("folders").UpdateMany(ctx, bson.M{"tid": tenant(c), "par": f.ID}, bson.M{"$set": bson.M{"par": f.Parent}}); e != nil {
			return e
		}
		if _, e := a.db.Collection("folders").DeleteOne(ctx, bson.M{"_id": f.ID, "tid": tenant(c)}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted folder", "folders", f.ID, f.Name+" · what it held moved up a level", f, nil)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Folder "+f.Name+" deleted; what it held moved up a level", nil)
}

// moveFile puts a file in another folder (parent), or at the top (blank).
func (a *App) moveFile(c *gin.Context) {
	if !requireWrite(c, "files") {
		return
	}
	var in struct {
		Folder string `json:"parent"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid move", err)
		return
	}
	var f File
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.db.Collection("files").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c), "is_delete": bson.M{"$ne": true}}).Decode(&f); e != nil {
			return e
		}
		if e := a.findFolder(ctx, tenant(c), in.Folder, nil); e != nil {
			return e
		}
		before := f
		f.Folder = in.Folder
		if _, e := a.db.Collection("files").UpdateOne(ctx, bson.M{"_id": f.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"fld": f.Folder}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "moved file", "files", f.ID, f.Name, before, f)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, f.Name+" moved", f)
}

func (a *App) uploadFile(c *gin.Context) {
	if !requireWrite(c, "files") {
		return
	}
	// ponytail: a video passes through the OS temp folder before UPLOAD_DIR, and a dropped connection
	// restarts it; read the multipart stream and send it in pieces if 2 GB uploads become common.
	header, err := c.FormFile("file")
	if err != nil {
		fail(c, 400, "Choose a file of up to 25 MB, or a video of up to 2 GB")
		return
	}
	name := cleanFileName(header.Filename)
	kind, allowed := fileTypes[strings.ToLower(filepath.Ext(name))]
	if !allowed || name == "" {
		fail(c, 400, "Upload a PDF, image, Word, Excel, CSV, text or ZIP file, or an MP4, MOV or WebM video")
		return
	}
	video := strings.HasPrefix(kind, "video/")
	if video && (header.Size < 1 || header.Size > maxVideoBytes) {
		fail(c, 400, "Videos must be between 1 byte and 2 GB")
		return
	}
	if !video && (header.Size < 1 || header.Size > maxFileBytes) {
		fail(c, 400, "Files must be between 1 byte and 25 MB")
		return
	}
	src, err := header.Open()
	if err != nil {
		fail(c, 400, "The file could not be read")
		return
	}
	defer src.Close()
	head := make([]byte, 512)
	n, _ := io.ReadFull(src, head)
	sniffed := http.DetectContentType(head[:n])
	// Images and PDFs open in the browser, so their bytes must really be what the name says.
	if (strings.HasPrefix(kind, "image/") || kind == "application/pdf") && !strings.HasPrefix(sniffed, strings.Split(kind, ";")[0]) {
		fail(c, 400, "The file's contents do not match its .pdf or image extension")
		return
	}
	if video && !videoBytes(head[:n]) {
		fail(c, 400, "The file's contents do not match its video extension")
		return
	}
	if _, err = src.Seek(0, io.SeekStart); err != nil {
		fail(c, 400, "The file could not be read")
		return
	}
	f := File{ID: uuid.NewString(), TenantID: tenant(c), Name: name, Type: kind, Size: header.Size, Folder: c.PostForm("folder"), CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID, ByName: actor(c).Name}
	if err = a.findFolder(c.Request.Context(), f.TenantID, f.Folder, nil); err != nil {
		operationError(c, err)
		return
	}
	f.Path = uploadRel(f.TenantID, "files", f.ID, strings.ToLower(filepath.Ext(name)), f.CreatedAt)
	stored := a.uploadPath(f.Path)
	if err = writeFile(stored, src); err != nil {
		log.Printf("request %s storing file failed: %v", c.Writer.Header().Get("X-Request-ID"), err)
		fail(c, 500, "The file could not be stored")
		return
	}
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.db.Collection("files").InsertOne(ctx, f); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "uploaded file", "files", f.ID, fmt.Sprintf("%s · %d KB", f.Name, f.Size/1024), nil, f)
	})
	if err != nil {
		_ = os.Remove(stored)
		dbError(c, err)
		return
	}
	ok(c, 201, f.Name+" uploaded", f)
}

// videoBytes: MP4 and MOV name their first box at byte 4; WebM starts with the EBML mark.
func videoBytes(b []byte) bool {
	return bytes.HasPrefix(b, []byte("\x1a\x45\xdf\xa3")) || (len(b) >= 8 && slices.Contains([]string{"ftyp", "moov", "mdat", "wide", "free"}, string(b[4:8])))
}

// writeFile copies into a temporary file beside path and renames it, so no half-written file is ever served.
func writeFile(path string, src io.Reader) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o750); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(filepath.Dir(path), ".upload-*")
	if err != nil {
		return err
	}
	_, err = io.Copy(tmp, src)
	if e := tmp.Close(); err == nil {
		err = e
	}
	if err == nil {
		err = os.Rename(tmp.Name(), path)
	}
	if err != nil {
		_ = os.Remove(tmp.Name())
	}
	return err
}

func (a *App) getFile(c *gin.Context) {
	var f File
	if err := a.db.Collection("files").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c), "is_delete": bson.M{"$ne": true}}).Decode(&f); err != nil {
		dbError(c, err)
		return
	}
	file, err := a.openUpload(f.Path)
	if err != nil {
		fail(c, 404, "The file is missing from storage; restore it from a backup")
		return
	}
	defer file.Close()
	disposition := "attachment"
	video := strings.HasPrefix(f.Type, "video/")
	if c.Query("download") == "" && (strings.HasPrefix(f.Type, "image/") || f.Type == "application/pdf" || video) {
		disposition = "inline"
		if f.Type == "application/pdf" {
			// The browser's PDF viewer needs to run inside the page; nothing else may.
			c.Header("Content-Security-Policy", "frame-ancestors 'none'")
		}
		if video {
			// Opened in its own tab, the browser's player loads the video under this page's policy.
			c.Header("Content-Security-Policy", "default-src 'none'; media-src 'self'; frame-ancestors 'none'")
		}
	}
	c.Header("Content-Type", f.Type)
	c.Header("Content-Disposition", mime.FormatMediaType(disposition, map[string]string{"filename": f.Name}))
	c.Header("Cache-Control", "private, max-age=3600")
	// ServeContent answers byte ranges: a <video> fetches the piece it needs as it plays or seeks, never the whole file.
	http.ServeContent(c.Writer, c.Request, "", f.CreatedAt, file)
}

// deleteFile is a soft delete like every other record: the bytes stay on disk and in backups.
func (a *App) deleteFile(c *gin.Context) {
	if !requireWrite(c, "files") {
		return
	}
	var f File
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.db.Collection("files").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c), "is_delete": bson.M{"$ne": true}}).Decode(&f); e != nil {
			return e
		}
		before := f
		now := time.Now().UTC().Truncate(time.Millisecond)
		f.IsDelete, f.DeletedAt = true, &now
		if _, e := a.db.Collection("files").UpdateOne(ctx, bson.M{"_id": f.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted file", "files", f.ID, f.Name+" · soft deleted", before, f)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, f.Name+" deleted", nil)
}
