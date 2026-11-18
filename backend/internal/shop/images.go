package shop

import (
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Listing photos: JPEG, PNG or WebP under 5 MB (the app shrinks them first), each a file under dir/<seller>/. Each may
// come with a small copy ("thumb", under 512 KB), which lists and the shop's front show to save data and time; the
// listing's own page shows the full photo.
const (
	maxImageBytes = 5 << 20
	maxThumbBytes = 512 << 10
)

// readImage reads an uploaded image field, checking its kind by its bytes; ok false: none, or not a photo.
func readImage(c *gin.Context, field string, limit int64) (data []byte, kind, ext string, good bool) {
	header, err := c.FormFile(field)
	if err != nil || header.Size < 1 || header.Size > limit {
		return nil, "", "", false
	}
	src, err := header.Open()
	if err != nil {
		return nil, "", "", false
	}
	defer src.Close()
	data, err = io.ReadAll(io.LimitReader(src, limit+1))
	kind = http.DetectContentType(data)
	ext, isImage := imageExt[kind]
	if err != nil || int64(len(data)) > limit || !isImage {
		return nil, "", "", false
	}
	return data, kind, ext, true
}

var imageExt = map[string]string{"image/jpeg": ".jpg", "image/png": ".png", "image/webp": ".webp"}

// uploadImage: POST /images, multipart "file": a photo the business may then put on its listings.
func (s *Service) uploadImage(c *gin.Context) {
	v := s.host.Viewer(c)
	if !mayList(c, v) {
		return
	}
	if _, err := uuid.Parse(v.CompanyID); err != nil {
		fail(c, 400, "Photos are kept by company") // the folder name: never a path outside dir
		return
	}
	data, kind, ext, good := readImage(c, "file", maxImageBytes)
	if !good {
		fail(c, 400, "Upload a JPEG, PNG or WebP photo under 5 MB")
		return
	}
	// The small copy is optional; one that is not a photo under 512 KB is refused, never stored.
	var thumb []byte
	var thumbExt string
	if _, e := c.FormFile("thumb"); e == nil {
		if thumb, _, thumbExt, good = readImage(c, "thumb", maxThumbBytes); !good {
			fail(c, 400, "The small copy must be a JPEG, PNG or WebP under 512 KB")
			return
		}
	}
	img := Image{ID: uuid.NewString(), Company: v.CompanyID, Type: kind, Size: int64(len(data)), At: time.Now().UTC().Truncate(time.Millisecond)}
	img.File = filepath.Join(v.CompanyID, img.ID+ext)
	full := filepath.Join(s.dir, img.File)
	err := os.MkdirAll(filepath.Dir(full), 0o750)
	if err == nil {
		err = os.WriteFile(full, data, 0o640)
	}
	if err == nil && thumb != nil {
		img.Thumb = filepath.Join(v.CompanyID, img.ID+".thumb"+thumbExt)
		err = os.WriteFile(filepath.Join(s.dir, img.Thumb), thumb, 0o640)
	}
	if err != nil {
		_ = os.Remove(full)
		log.Printf("shop: storing a photo failed: %v", err)
		fail(c, 500, "The photo could not be stored")
		return
	}
	if _, err = s.col("images").InsertOne(c.Request.Context(), img); err != nil {
		_ = os.Remove(full)
		if img.Thumb != "" {
			_ = os.Remove(filepath.Join(s.dir, img.Thumb))
		}
		dbFail(c, err)
		return
	}
	ok(c, 201, "Photo uploaded", img)
}

// getImage: GET /images/:id, for any signed-in business: listings are for everyone on the shop. ?size=thumb sends the
// small copy, or the photo itself when it has none.
func (s *Service) getImage(c *gin.Context) {
	var img Image
	if err := s.col("images").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id")}).Decode(&img); err != nil {
		dbFail(c, err)
		return
	}
	file, kind := img.File, img.Type
	if c.Query("size") == "thumb" && img.Thumb != "" {
		file, kind = img.Thumb, thumbType(img.Thumb)
	}
	f, err := os.Open(filepath.Join(s.dir, file))
	if err != nil {
		fail(c, 404, "The photo is missing")
		return
	}
	defer f.Close()
	c.Header("Content-Type", kind)
	c.Header("Cache-Control", "private, max-age=31536000, immutable")
	http.ServeContent(c.Writer, c.Request, "", img.At, f)
}

// dropFiles removes a business's photo folder.
func (s *Service) dropFiles(companyID string) error {
	if _, err := uuid.Parse(companyID); err != nil {
		return nil // never a path outside dir
	}
	return os.RemoveAll(filepath.Join(s.dir, companyID))
}

// thumbType is a small copy's type, by the extension it was stored with.
func thumbType(file string) string {
	for kind, ext := range imageExt {
		if filepath.Ext(file) == ext {
			return kind
		}
	}
	return "application/octet-stream"
}
