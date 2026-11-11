package app

import (
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"
	"time"
	"unicode"
)

// uploadRel: Every upload is stored under UPLOAD_DIR as <company>/<use>/<year>/<month>/<id><ext>, where use is
// products or signatures for images. Records keep that relative path.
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
