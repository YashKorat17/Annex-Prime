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

// Listing photos: JPEG, PNG or WebP under 5 MB (the app shrinks them first), each a file under dir/<seller>/.
const maxImageBytes = 5 << 20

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
	header, err := c.FormFile("file")
	if err != nil || header.Size < 1 || header.Size > maxImageBytes {
		fail(c, 400, "Upload a JPEG, PNG or WebP photo under 5 MB")
		return
	}
	src, err := header.Open()
	if err != nil {
		fail(c, 400, "The photo could not be read")
		return
	}
	defer src.Close()
	data, err := io.ReadAll(io.LimitReader(src, maxImageBytes+1))
	kind := http.DetectContentType(data)
	ext, isImage := imageExt[kind]
	if err != nil || len(data) > maxImageBytes || !isImage {
		fail(c, 400, "Upload a JPEG, PNG or WebP photo under 5 MB")
		return
	}
	img := Image{ID: uuid.NewString(), Company: v.CompanyID, Type: kind, Size: int64(len(data)), At: time.Now().UTC().Truncate(time.Millisecond)}
	img.File = filepath.Join(v.CompanyID, img.ID+ext)
	full := filepath.Join(s.dir, img.File)
	if err = os.MkdirAll(filepath.Dir(full), 0o750); err == nil {
		err = os.WriteFile(full, data, 0o640)
	}
	if err != nil {
		log.Printf("shop: storing a photo failed: %v", err)
		fail(c, 500, "The photo could not be stored")
		return
	}
	if _, err = s.col("images").InsertOne(c.Request.Context(), img); err != nil {
		_ = os.Remove(full)
		dbFail(c, err)
		return
	}
	ok(c, 201, "Photo uploaded", img)
}

// getImage: GET /images/:id, for any signed-in business: listings are for everyone on the shop.
func (s *Service) getImage(c *gin.Context) {
	var img Image
	if err := s.col("images").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id")}).Decode(&img); err != nil {
		dbFail(c, err)
		return
	}
	f, err := os.Open(filepath.Join(s.dir, img.File))
	if err != nil {
		fail(c, 404, "The photo is missing")
		return
	}
	defer f.Close()
	c.Header("Content-Type", img.Type)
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
