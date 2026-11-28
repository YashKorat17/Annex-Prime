package app

import (
	"context"
	"errors"
	"io"
	"log"
	"os"
	"path"
	"strconv"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Uploads in parts, for posts' videos and photos of any length up to maxVideoBytes: a request through Cloudflare carries
// at most 100 MB, and a dropped connection should cost one part, not the whole video. The app opens an upload with the
// file's size, sends it in parts of uploadChunk in order (a part sent again is taken once), then names the upload when
// it posts (createPost). An upload not posted within uploadLife is removed.

const (
	uploadChunk    = 16 << 20
	uploadLife     = 24 * time.Hour
	maxOpenUploads = 30 // a company's uploads not yet posted
)

// PostUpload is one file going up; its bytes are at Path under UPLOAD_DIR until it is posted.
type PostUpload struct {
	ID       string    `bson:"_id" json:"id"`
	TenantID string    `bson:"tid" json:"-"`
	By       string    `bson:"uid" json:"-"`
	Size     int64     `bson:"size" json:"size"`
	Got      int64     `bson:"got" json:"received"`
	Path     string    `bson:"path" json:"-"`
	At       time.Time `bson:"at" json:"-"`
}

// startUpload: POST /posts/uploads {size}.
func (a *App) startUpload(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	var in struct {
		Size int64 `json:"size"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || in.Size < 1 {
		fail(c, 400, "Send the file's size")
		return
	}
	if in.Size > maxVideoBytes {
		fail(c, 400, "A file can be up to 2 GB")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	if n, err := a.files.Collection("post_uploads").CountDocuments(ctx, bson.M{"tid": tid}); err != nil || n >= maxOpenUploads {
		if err != nil {
			dbError(c, err)
		} else {
			fail(c, 429, "Too many uploads are open; post or cancel some first")
		}
		return
	}
	u := PostUpload{ID: uuid.NewString(), TenantID: tid, By: actor(c).ID, Size: in.Size, At: time.Now().UTC().Truncate(time.Millisecond)}
	u.Path = path.Join(tid, "tmp", u.ID+".part")
	if err := os.MkdirAll(path.Dir(a.uploadPath(u.Path)), 0o750); err != nil {
		log.Printf("uploads: %v", err)
		fail(c, 500, "The upload could not start")
		return
	}
	f, err := os.OpenFile(a.uploadPath(u.Path), os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o640)
	if err != nil {
		log.Printf("uploads: %v", err)
		fail(c, 500, "The upload could not start")
		return
	}
	_ = f.Close()
	if _, err = a.files.Collection("post_uploads").InsertOne(ctx, u); err != nil {
		_ = os.Remove(a.uploadPath(u.Path))
		dbError(c, err)
		return
	}
	ok(c, 201, "Upload started", gin.H{"id": u.ID, "chunk": uploadChunk})
}

func (a *App) ownUpload(c *gin.Context, id string) (PostUpload, bool) {
	var u PostUpload
	err := a.files.Collection("post_uploads").FindOne(c.Request.Context(), bson.M{"_id": id, "tid": tenant(c)}).Decode(&u)
	if err != nil {
		if errors.Is(err, mongo.ErrNoDocuments) {
			fail(c, 404, "This upload has ended; send the file again")
		} else {
			dbError(c, err)
		}
		return u, false
	}
	return u, true
}

// putChunk: PUT /posts/uploads/:id?offset=, one part, the request's body. A part already received answers with what
// was received, so a retry after a lost answer goes on from there.
func (a *App) putChunk(c *gin.Context) {
	if !requireWrite(c, "posts") {
		return
	}
	u, found := a.ownUpload(c, c.Param("id"))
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
	want := min(int64(uploadChunk), u.Size-offset)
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
	res, err := a.files.Collection("post_uploads").UpdateOne(c.Request.Context(), bson.M{"_id": u.ID, "got": offset}, bson.M{"$set": bson.M{"got": offset + n}})
	if err != nil {
		dbError(c, err)
		return
	}
	got := offset + n
	if res.MatchedCount == 0 {
		var now PostUpload
		_ = a.files.Collection("post_uploads").FindOne(c.Request.Context(), bson.M{"_id": u.ID}).Decode(&now)
		got = now.Got
	}
	ok(c, 200, "Received", gin.H{"received": got, "size": u.Size})
}

// cancelUpload: DELETE /posts/uploads/:id.
func (a *App) cancelUpload(c *gin.Context) {
	u, found := a.ownUpload(c, c.Param("id"))
	if !found {
		return
	}
	a.dropUpload(c.Request.Context(), u)
	ok(c, 200, "Cancelled", nil)
}

func (a *App) dropUpload(ctx context.Context, u PostUpload) {
	if validUpload(u.TenantID, u.Path) {
		_ = os.Remove(a.uploadPath(u.Path))
	}
	_, _ = a.files.Collection("post_uploads").DeleteOne(ctx, bson.M{"_id": u.ID})
}

// takeUpload checks a finished upload of the signed-in company as storeMedia checks a file, and moves it to its place
// as a post's file; the upload is gone after, whether it was taken or not.
func (a *App) takeUpload(c *gin.Context, id string, rel func(ext string) string, videoOK, imageOK bool) (m PostMedia, problem string, err error) {
	u, found := PostUpload{}, false
	if e := a.files.Collection("post_uploads").FindOne(c.Request.Context(), bson.M{"_id": id, "tid": tenant(c)}).Decode(&u); e == nil {
		found = true
	}
	if !found {
		return m, "An upload has ended; send the file again", nil
	}
	defer a.dropUpload(context.WithoutCancel(c.Request.Context()), u)
	if u.Got != u.Size {
		return m, "A file has not finished going up; send it again", nil
	}
	f, err := a.openUpload(u.Path)
	if err != nil {
		return m, "", err
	}
	head := make([]byte, 512)
	n, _ := io.ReadFull(f, head)
	_ = f.Close()
	kind, ext := sniffMedia(head[:n])
	if problem = mediaProblem(kind, u.Size, videoOK, imageOK); problem != "" {
		return m, problem, nil
	}
	m.Type, m.Size, m.Path = kind, u.Size, rel(ext)
	dest := a.uploadPath(m.Path)
	if err = os.MkdirAll(path.Dir(dest), 0o750); err != nil {
		return m, "", err
	}
	return m, "", os.Rename(a.uploadPath(u.Path), dest)
}

// mediaProblem says what is wrong with a file of this kind and size for a post, or "".
func mediaProblem(kind string, size int64, videoOK, imageOK bool) string {
	switch {
	case kind == "":
		return "Upload photos (JPEG, PNG or WebP) or videos (MP4, MOV or WebM)"
	case isVideo(kind) && !videoOK:
		return "This kind of post takes photos only"
	case !isVideo(kind) && !imageOK:
		return "A reel is a video"
	case isVideo(kind) && size > maxVideoBytes:
		return "A video can be up to 2 GB"
	case !isVideo(kind) && size > maxPhotoBytes:
		return "A photo must be under 20 MB"
	}
	return ""
}

// expireUploads removes uploads not posted within uploadLife.
func (a *App) expireUploads() {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
	defer cancel()
	var old []PostUpload
	cur, err := a.files.Collection("post_uploads").Find(ctx, bson.M{"at": bson.M{"$lt": time.Now().Add(-uploadLife)}}, options.Find().SetLimit(500))
	if err == nil {
		err = cur.All(ctx, &old)
	}
	if err != nil {
		log.Printf("upload clean-up: %v", err)
		return
	}
	for _, u := range old {
		a.dropUpload(ctx, u)
	}
}
