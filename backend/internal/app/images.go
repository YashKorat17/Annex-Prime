package app

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Product photos and signatures are files under UPLOAD_DIR (see uploadRel); MongoDB keeps what each
// one is. The browser shrinks photos before upload, so 5 MB is plenty.
const maxImageBytes = 5 << 20

var imageExt = map[string]string{"image/jpeg": ".jpg", "image/png": ".png", "image/webp": ".webp"}

// imageUses: what an image is for, and the module whose write access uploading one needs
// (signatures and logos belong to print settings, which administrators change; banners top a shared link).
var imageUses = map[string]string{"products": "products", "signatures": "team", "logos": "team", "banners": "links"}

func (a *App) uploadImage(c *gin.Context) {
	use := c.DefaultPostForm("use", "products")
	module, known := imageUses[use]
	if !known {
		fail(c, 400, "Images are for products, signatures, logos or link banners")
		return
	}
	if !requireWrite(c, module) {
		return
	}
	header, err := c.FormFile("file")
	if err != nil || header.Size < 1 || header.Size > maxImageBytes {
		fail(c, 400, "Upload a JPEG, PNG or WebP image under 5 MB")
		return
	}
	src, err := header.Open()
	if err != nil {
		fail(c, 400, "The image could not be read")
		return
	}
	defer src.Close()
	data, err := io.ReadAll(io.LimitReader(src, maxImageBytes+1))
	kind := http.DetectContentType(data)
	ext, isImage := imageExt[kind]
	if err != nil || len(data) > maxImageBytes || !isImage {
		fail(c, 400, "Upload a JPEG, PNG or WebP image under 5 MB")
		return
	}
	img := Image{ID: uuid.NewString(), TenantID: tenant(c), Use: use, Name: cleanFileName(header.Filename), Type: kind, Size: int64(len(data)), CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID}
	img.Path = uploadRel(img.TenantID, use, img.ID, ext, img.CreatedAt)
	if err = writeFile(a.uploadPath(img.Path), bytes.NewReader(data)); err != nil {
		log.Printf("request %s storing image failed: %v", c.Writer.Header().Get("X-Request-ID"), err)
		fail(c, 500, "The image could not be stored")
		return
	}
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.db.Collection("images").InsertOne(ctx, img); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "uploaded image", "images", img.ID, fmt.Sprintf("%s · %s · %d KB", use, kind, img.Size/1024), nil, img)
	})
	if err != nil {
		_ = os.Remove(a.uploadPath(img.Path))
		dbError(c, err)
		return
	}
	ok(c, 201, "Image uploaded", img)
}

func (a *App) getImage(c *gin.Context) {
	var img Image
	if err := a.db.Collection("images").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&img); err != nil {
		dbError(c, err)
		return
	}
	f, err := a.openUpload(img.Path)
	if err != nil {
		fail(c, 404, "The image is missing from storage; restore it from a backup")
		return
	}
	defer f.Close()
	c.Header("Content-Type", img.Type)
	c.Header("Cache-Control", "private, max-age=31536000, immutable")
	http.ServeContent(c.Writer, c.Request, "", img.CreatedAt, f)
}
