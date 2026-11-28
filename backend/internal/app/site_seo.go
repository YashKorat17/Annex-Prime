package app

import (
	"html"
	"strings"

	"github.com/gin-gonic/gin"
)

// The public site's address, and what it tells search engines: robots.txt keeps them off the workspace, customers'
// pages and the API; sitemap.xml lists the site's own pages. AnnexMart has no public pages: it lives inside AnnexOne,
// for businesses signed in (annexmart.go, posts.go).

// siteBase is the public address of the site: https://<DOMAIN>, or the request's own.
func (a *App) siteBase(c *gin.Context) string {
	if a.cfg.Domain != "" {
		return "https://" + a.cfg.Domain
	}
	return hostOrigin(c)
}

// hostOrigin is the scheme and host the request came to, https behind Caddy (X-Forwarded-Proto).
func hostOrigin(c *gin.Context) string {
	if c.Request.TLS != nil || c.GetHeader("X-Forwarded-Proto") == "https" {
		return "https://" + c.Request.Host
	}
	return "http://" + c.Request.Host
}

// robots: GET /robots.txt. The workspace, customers' pages and the API stay out of search; the site is in.
func (a *App) robots(c *gin.Context) {
	// A cloud site's address answers its own robots.txt (hostGate, cloud.go); with AnnexOne Cloud off it has nothing.
	if slug := a.hostSlug(c.Request.Host); slug != "" {
		cloudPage(c, 404, "No site here", "No site has this address.")
		return
	}
	c.Header("Content-Type", "text/plain; charset=utf-8")
	if a.onMaster(c) {
		c.String(200, "User-agent: *\nDisallow: /\n")
		return
	}
	c.String(200, "User-agent: *\nAllow: /$\nAllow: /plans\nAllow: /downloads\nAllow: /privacy\nAllow: /terms\nDisallow: /api/\nDisallow: /login\nDisallow: /register\nDisallow: /s/\nDisallow: /c/\nDisallow: /t/\nDisallow: /pay/\nDisallow: /m\nSitemap: "+a.siteBase(c)+"/sitemap.xml\n")
}

// sitemap: GET /sitemap.xml, the site's own pages.
func (a *App) sitemap(c *gin.Context) {
	if slug := a.hostSlug(c.Request.Host); slug != "" {
		cloudPage(c, 404, "No site here", "No site has this address.")
		return
	}
	if a.onMaster(c) {
		fail(c, 404, "Not found")
		return
	}
	base := a.siteBase(c)
	var b strings.Builder
	b.WriteString(`<?xml version="1.0" encoding="UTF-8"?>` + "\n" + `<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">` + "\n")
	for _, p := range []string{"/", "/plans", "/downloads"} {
		b.WriteString("<url><loc>" + html.EscapeString(base+p) + "</loc></url>\n")
	}
	b.WriteString("</urlset>\n")
	c.Header("Content-Type", "application/xml; charset=utf-8")
	c.String(200, b.String())
}
