package app

import (
	"net/http/httptest"
	"testing"

	"github.com/gin-gonic/gin"
)

// The master console and the app are two services on one port: each address answers only its own API.
func TestHostGate(t *testing.T) {
	gin.SetMode(gin.TestMode)
	a := &App{cfg: Config{Domain: "one.anxme.in"}}
	r := gin.New()
	r.Use(a.hostGate)
	r.Any("/*any", func(c *gin.Context) { c.String(200, "through") })
	cases := []struct {
		host, method, path string
		want               int
	}{
		{"master.one.anxme.in", "GET", "/api/root/overview", 200},
		{"master.one.anxme.in", "POST", "/api/auth/login", 200},
		{"master.one.anxme.in", "GET", "/api/backups", 200},
		{"master.one.anxme.in", "POST", "/api/devices/main", 404}, // no main device on master: the emailed code proves the browser
		{"master.one.anxme.in", "GET", "/api/devices", 404},
		{"master.one.anxme.in", "GET", "/", 200}, // its page
		{"master.one.anxme.in", "GET", "/api/records/products", 404},
		{"master.one.anxme.in", "POST", "/api/auth/register", 404},
		{"master.one.anxme.in", "POST", "/api/auth/mpin", 404},
		{"master.one.anxme.in", "GET", "/api/shop/listings", 404},
		{"master.one.anxme.in", "POST", "/api/devices/mpin", 404},
		{"MASTER.one.anxme.in:443", "GET", "/api/root/overview", 200},
		{"one.anxme.in", "GET", "/api/root/overview", 404},
		{"one.anxme.in", "GET", "/api/backups/x", 404},
		{"shreeram.one.anxme.in", "GET", "/api/root/accounts", 404},
		{"one.anxme.in", "GET", "/api/records/products", 200},
		{"one.anxme.in", "POST", "/api/auth/login", 200},
	}
	for _, tc := range cases {
		w := httptest.NewRecorder()
		req := httptest.NewRequest(tc.method, tc.path, nil)
		req.Host = tc.host
		r.ServeHTTP(w, req)
		if w.Code != tc.want {
			t.Errorf("%s %s %s: %d, want %d", tc.host, tc.method, tc.path, w.Code, tc.want)
		}
	}
	if got := a.hostSlug("master.one.anxme.in"); got != "" {
		t.Errorf("master is read as the shop %q", got)
	}
}
