package app

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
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
const (
	maxImageBytes = 5 << 20
	maxThumbBytes = 512 << 10
)

// formImage reads an uploaded image field and checks its kind by its bytes; good false: none, or not a photo.
func formImage(c *gin.Context, field string, limit int64) (data []byte, kind, ext string, good bool) {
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

// openImage opens an image's file, or its small copy when asked and it has one, with the type to send.
func (a *App) openImage(img Image, small bool) (*os.File, string, error) {
	if small && img.Thumb != "" && validUpload(img.TenantID, img.Thumb) {
		if f, err := a.openUpload(img.Thumb); err == nil {
			return f, img.ThumbType, nil
		}
	}
	f, err := a.openUpload(img.Path)
	return f, img.Type, err
}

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
	data, kind, ext, good := formImage(c, "file", maxImageBytes)
	if !good {
		fail(c, 400, "Upload a JPEG, PNG or WebP image under 5 MB")
		return
	}
	// A small copy (thumb) is optional: lists and a shop's front show it, so they load quickly on a phone.
	var thumb []byte
	var thumbKind, thumbExt string
	if _, e := c.FormFile("thumb"); e == nil {
		if thumb, thumbKind, thumbExt, good = formImage(c, "thumb", maxThumbBytes); !good {
			fail(c, 400, "The small copy must be a JPEG, PNG or WebP under 512 KB")
			return
		}
	}
	name := ""
	if header, e := c.FormFile("file"); e == nil {
		name = header.Filename
	}
	img := Image{ID: uuid.NewString(), TenantID: tenant(c), Use: use, Name: cleanFileName(name), Type: kind, Size: int64(len(data)), CreatedAt: time.Now().UTC().Truncate(time.Millisecond), CreatedBy: actor(c).ID}
	img.Path = uploadRel(img.TenantID, use, img.ID, ext, img.CreatedAt)
	err := writeFile(a.uploadPath(img.Path), bytes.NewReader(data))
	if err == nil && thumb != nil {
		img.Thumb, img.ThumbType = uploadRel(img.TenantID, use, img.ID+".thumb", thumbExt, img.CreatedAt), thumbKind
		err = writeFile(a.uploadPath(img.Thumb), bytes.NewReader(thumb))
	}
	if err != nil {
		_ = os.Remove(a.uploadPath(img.Path))
		log.Printf("request %s storing image failed: %v", c.Writer.Header().Get("X-Request-ID"), err)
		fail(c, 500, "The image could not be stored")
		return
	}
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.files.Collection("images").InsertOne(ctx, img); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "uploaded image", "images", img.ID, fmt.Sprintf("%s · %s · %d KB", use, kind, img.Size/1024), nil, img)
	})
	if err != nil {
		_ = os.Remove(a.uploadPath(img.Path))
		if img.Thumb != "" {
			_ = os.Remove(a.uploadPath(img.Thumb))
		}
		dbError(c, err)
		return
	}
	ok(c, 201, "Image uploaded", img)
}

func (a *App) getImage(c *gin.Context) {
	var img Image
	ctx := c.Request.Context()
	err := a.files.Collection("images").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&img)
	// A business's logo goes on every bill it gives, so any signed-in business may read it: a bill received on AES
	// prints with its seller's logo. Every other image stays inside its company.
	if errors.Is(err, mongo.ErrNoDocuments) {
		if n, e := a.db.Collection("companies").CountDocuments(ctx, bson.M{"logo_img": c.Param("id")}, options.Count().SetLimit(1)); e == nil && n > 0 {
			err = a.files.Collection("images").FindOne(ctx, bson.M{"_id": c.Param("id")}).Decode(&img)
		}
	}
	// The signature an AES acceptance was signed with shows to both businesses of that record (aesaccept.go).
	if errors.Is(err, mongo.ErrNoDocuments) {
		for _, kind := range aesKinds {
			if n, e := a.col(kind).CountDocuments(ctx, bson.M{"aes_accept.sign": c.Param("id"), "$or": bson.A{bson.M{"tid": tenant(c)}, bson.M{"aes_to": tenant(c)}}}, options.Count().SetLimit(1)); e == nil && n > 0 {
				err = a.files.Collection("images").FindOne(ctx, bson.M{"_id": c.Param("id")}).Decode(&img)
				break
			}
		}
	}
	if err != nil {
		dbError(c, err)
		return
	}
	f, kind, err := a.openImage(img, c.Query("size") == "thumb")
	if err != nil {
		fail(c, 404, "The image is missing from storage; restore it from a backup")
		return
	}
	defer f.Close()
	c.Header("Content-Type", kind)
	c.Header("Cache-Control", "private, max-age=31536000, immutable")
	http.ServeContent(c.Writer, c.Request, "", img.CreatedAt, f)
}
