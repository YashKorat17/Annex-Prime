package app

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"html"
	"net/url"
	"regexp"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// What search engines and link previews read of a shop's site. The site built in AnnexOne Desktop is the same for every
// shop that picks it, so the server writes each shop's own head into its index.html as it sends it: the title, the
// description (the link's, else the site's, else one made from the business), search words, the canonical address,
// Open Graph and Twitter cards, and schema.org data (the store and its products; on a product's page, the product and
// its offer). A product has its own address, /p/<product ID>, that search can list: the page opens the site at
// #product/<ID>, the site's own route. At the shop's own address, robots.txt and sitemap.xml are the shop's.

var (
	headOpen    = regexp.MustCompile(`(?i)<head(\s[^>]*)?>`)
	charsetMeta = regexp.MustCompile(`(?i)<meta\s[^>]*charset[^>]*>`)
	oldTitle    = regexp.MustCompile(`(?is)<title[^>]*>.*?</title>`)
	oldMeta     = regexp.MustCompile(`(?i)<meta\s[^>]*(name|property)\s*=\s*["']?(description|keywords|robots|og:[a-z:_]+|twitter:[a-z:_]+)["'\s>][^>]*>`)
	oldCanon    = regexp.MustCompile(`(?i)<link\s[^>]*rel\s*=\s*["']?canonical["'\s>][^>]*>`)
	hasBase     = regexp.MustCompile(`(?i)<base\s`)
	ourBase     = regexp.MustCompile(`<base href="[^"]*">`)
	productPath = regexp.MustCompile(`^/p/([A-Za-z0-9_-]{1,64})/?$`)
)

// shopBase is a shop's public address: its own web address, else /w/<token> on this server.
func (a *App) shopBase(c *gin.Context, link Link) string {
	if link.Slug != "" && a.cfg.Domain != "" {
		return "https://" + link.Slug + "." + a.cfg.Domain
	}
	return hostOrigin(c) + "/w/" + url.PathEscape(link.Token)
}

// shopImage is the public address of a link's banner or of one of its products' photos (linkImage).
func shopImage(base string, link Link, id string) string {
	if id == "" {
		return ""
	}
	key := link.Token
	if link.Slug != "" {
		key = link.Slug
	}
	origin, _, _ := strings.Cut(base, "/w/")
	return origin + "/api/public/links/" + url.PathEscape(key) + "/images/" + url.PathEscape(id)
}

func shopTitle(link Link, site *Site, co Company) string {
	title := link.Name
	if link.BannerTitle != "" {
		title = link.BannerTitle
	} else if site != nil && site.Title != "" {
		title = site.Title
	}
	if co.Name != "" && !strings.Contains(strings.ToLower(title), strings.ToLower(co.Name)) {
		title += " | " + co.Name
	}
	return clipText(title, 70)
}

func shopDescription(link Link, site *Site, co Company) string {
	texts := []string{link.Description, "", link.About, link.BannerText}
	if site != nil {
		texts[1] = site.About
	}
	for _, t := range texts {
		if t = strings.TrimSpace(t); t != "" {
			return clipText(t, 160)
		}
	}
	where := strings.Join(nonBlank(co.City, co.State), ", ")
	if where != "" {
		where = " in " + where
	}
	return clipText(fmt.Sprintf("Shop %s online from %s%s. See every product with its photos and order in a few taps.", link.Name, co.Name, where), 160)
}

func productDescription(p shopProduct, shop string) string {
	for _, b := range p.Blocks {
		if t := strings.TrimSpace(b.Text); t != "" {
			return clipText(t, 160)
		}
	}
	if t := strings.TrimSpace(p.Notes); t != "" {
		return clipText(t, 160)
	}
	parts := nonBlank(p.Purity, p.Category)
	if p.WeightMg > 0 {
		parts = append(parts, fmt.Sprintf("%.3f g", float64(p.WeightMg)/1000))
	}
	about := ""
	if len(parts) > 0 {
		about = " (" + strings.Join(parts, ", ") + ")"
	}
	return clipText(p.Name+about+" from "+shop+".", 160)
}

func nonBlank(s ...string) []string {
	out := []string{}
	for _, v := range s {
		if v = strings.TrimSpace(v); v != "" {
			out = append(out, v)
		}
	}
	return out
}

// shopProductPage is the product a /p/<ID> path names, or "" for any other path.
func shopProductPage(clean string) string {
	if m := productPath.FindStringSubmatch(clean); m != nil {
		return m[1]
	}
	return ""
}

// shopStore is the schema.org store a shop's pages belong to.
func shopStoreLD(base string, link Link, co Company, description, image string) map[string]any {
	kind := "Store"
	if industryOf(co).Key == "jewellery" {
		kind = "JewelryStore"
	}
	store := map[string]any{"@type": kind, "@id": base + "/#store", "name": co.Name, "url": base + "/", "description": description}
	if image != "" {
		store["image"] = image
	}
	if co.Phone != "" {
		store["telephone"] = co.Phone
	}
	if co.Email != "" {
		store["email"] = co.Email
	}
	address := map[string]any{"@type": "PostalAddress", "addressCountry": "IN"}
	for k, v := range map[string]string{"addressLocality": co.City, "addressRegion": co.State} {
		if v != "" {
			address[k] = v
		}
	}
	if link.ShowAddress {
		for k, v := range map[string]string{"streetAddress": co.Address, "postalCode": co.Pincode} {
			if v != "" {
				address[k] = v
			}
		}
	}
	store["address"] = address
	return store
}

func productLD(base string, link Link, p shopProduct, description string) map[string]any {
	item := map[string]any{"@type": "Product", "@id": base + "/p/" + p.ID, "name": p.Name, "url": base + "/p/" + p.ID, "description": description}
	images := []string{}
	for _, id := range p.Images {
		images = append(images, shopImage(base, link, id))
	}
	if len(images) > 0 {
		item["image"] = images
	}
	if p.Code != "" {
		item["sku"] = p.Code
	}
	if p.Category != "" {
		item["category"] = p.Category
	}
	availability := "https://schema.org/InStock"
	if p.Available != nil && !*p.Available {
		availability = "https://schema.org/OutOfStock"
	}
	if p.PricePaise > 0 {
		item["offers"] = map[string]any{"@type": "Offer", "url": base + "/p/" + p.ID, "priceCurrency": "INR", "price": fmt.Sprintf("%.2f", float64(p.PricePaise)/100), "availability": availability, "seller": map[string]any{"@id": base + "/#store"}}
	}
	if p.Comments > 0 && p.Stars > 0 {
		item["aggregateRating"] = map[string]any{"@type": "AggregateRating", "ratingValue": fmt.Sprintf("%.1f", float64(p.Stars)/10), "reviewCount": p.Comments}
	}
	return item
}

// shopHead is the head written into a shop's index.html for this page; product is "" on any page but a product's, and found
// says whether the shop sells it.
func (a *App) shopHead(ctx context.Context, c *gin.Context, link Link, co Company, product, nonce string, deep bool) (head string, found bool, err error) {
	var ids []string
	if product != "" {
		ids = []string{product}
	}
	cat, err := a.shopCatalog(ctx, link, co, ids)
	if err != nil {
		return "", false, err
	}
	found = product != "" && len(cat.products) == 1
	base := a.shopBase(c, link)
	shop := shopTitle(link, cat.site, co)
	imgID := link.BannerImage
	if imgID == "" && cat.site != nil {
		imgID = cat.site.OGImage
	}
	title, description, canonical, image, kind := shop, shopDescription(link, cat.site, co), base+"/", shopImage(base, link, imgID), "website"
	if strings.HasPrefix(imgID, "http://") || strings.HasPrefix(imgID, "https://") {
		image = imgID
	}
	graph := []any{
		shopStoreLD(base, link, co, description, image),
		map[string]any{
			"@type": "WebSite", "@id": base + "/#site", "url": base + "/", "name": shop, "description": description, "inLanguage": "en-IN",
			"publisher": map[string]any{"@id": base + "/#store"},
			"potentialAction": map[string]any{
				"@type": "SearchAction", "target": base + "/#products?q={search_term_string}", "query-input": "required name=search_term_string",
			},
		},
	}
	var price int64
	if found {
		p := cat.products[0]
		if !link.NoComments {
			a.commentCounts(ctx, link.TenantID, cat.products)
			p = cat.products[0]
		}
		title, description, canonical, kind, price = clipText(p.Name+" | "+shop, 70), productDescription(p, shop), base+"/p/"+p.ID, "product", p.PricePaise
		if len(p.Images) > 0 {
			image = shopImage(base, link, p.Images[0])
		}
		graph = append(graph, productLD(base, link, p, description), map[string]any{"@type": "BreadcrumbList", "itemListElement": []any{
			map[string]any{"@type": "ListItem", "position": 1, "name": shop, "item": base + "/"},
			map[string]any{"@type": "ListItem", "position": 2, "name": p.Name, "item": canonical},
		}})
	} else {
		items := []any{}
		for i, p := range cat.products {
			if i == 30 {
				break
			}
			items = append(items, map[string]any{"@type": "ListItem", "position": i + 1, "url": base + "/p/" + p.ID, "name": p.Name})
		}
		if len(items) > 0 {
			graph = append(graph, map[string]any{"@type": "ItemList", "name": shop, "numberOfItems": len(cat.products), "itemListElement": items})
		}
	}
	ld, _ := json.Marshal(map[string]any{"@context": "https://schema.org", "@graph": graph}) // HTML-safe: <, > and & are escaped

	kw := link.Keywords
	if len(kw) == 0 && cat.site != nil {
		kw = cat.site.Keywords
	}
	author := co.Name
	if cat.site != nil && cat.site.Author != "" {
		author = cat.site.Author
	}
	e := html.EscapeString
	var b strings.Builder
	meta := func(attr, name, value string) {
		if value != "" {
			b.WriteString(`<meta ` + attr + `="` + name + `" content="` + e(value) + `">`)
		}
	}
	b.WriteString("\n<title>" + e(title) + "</title>")
	meta("name", "description", description)
	meta("name", "keywords", strings.Join(kw, ", "))
	meta("name", "author", author)
	robots := "index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1"
	if link.NoIndex {
		robots = "noindex, nofollow"
	}
	meta("name", "robots", robots)
	b.WriteString(`<link rel="canonical" href="` + e(canonical) + `">`)
	b.WriteString(`<link rel="alternate" hreflang="en-IN" href="` + e(canonical) + `">`)
	meta("property", "og:type", kind)
	meta("property", "og:site_name", shop)
	meta("property", "og:title", title)
	meta("property", "og:description", description)
	meta("property", "og:url", canonical)
	meta("property", "og:image", image)
	if image != "" {
		meta("property", "og:image:alt", title)
	}
	meta("property", "og:locale", "en_IN")
	if price > 0 {
		meta("property", "product:price:amount", fmt.Sprintf("%.2f", float64(price)/100))
		meta("property", "product:price:currency", "INR")
	}
	card := "summary"
	if image != "" {
		card = "summary_large_image"
	}
	meta("name", "twitter:card", card)
	meta("name", "twitter:title", title)
	meta("name", "twitter:description", description)
	meta("name", "twitter:image", image)
	if image != "" {
		meta("name", "twitter:image:alt", title)
	}
	b.WriteString(`<script type="application/ld+json">` + string(ld) + `</script>`)
	// A deeper path than the shop's root: the site's own files stay relative to its root, and a product's address opens
	// the site's product route.
	if deep {
		root := "/"
		if strings.Contains(base, "/w/") {
			root = "/w/" + url.PathEscape(link.Token) + "/"
		}
		b.WriteString(`<base href="` + e(root) + `">`)
	}
	if found {
		route, _ := json.Marshal("#product/" + product)
		b.WriteString(`<script nonce="` + nonce + `">if(!location.hash)history.replaceState(null,"",location.pathname+location.search+` + string(route) + `)</script>`)
	}
	b.WriteString("\n")
	return b.String(), found, nil
}

// withShopHead takes the site's own title, description, search, social and canonical tags out of its page and puts the
// shop's head at the top of <head>, after its charset (a page without a head gets it first).
func withShopHead(page []byte, head string, deep bool) []byte {
	page = oldTitle.ReplaceAll(page, nil)
	page = oldMeta.ReplaceAll(page, nil)
	page = oldCanon.ReplaceAll(page, nil)
	if deep && hasBase.Match(page) {
		head = ourBase.ReplaceAllString(head, "")
	}
	if loc := headOpen.FindIndex(page); loc != nil {
		if cs := charsetMeta.FindIndex(page[loc[1]:]); cs != nil && cs[0] < 200 {
			loc[1] += cs[1]
		}
		return bytes.Join([][]byte{page[:loc[1]], []byte(head), page[loc[1]:]}, nil)
	}
	return append([]byte(head), page...)
}

// shopRobots is robots.txt at a shop's own address: everything but the API, unless the link stays out of search.
func (a *App) shopRobots(c *gin.Context, slug string) {
	c.Header("Content-Type", "text/plain; charset=utf-8")
	link, _, open := a.openShop(c.Request.Context(), slug)
	if !open || link.NoIndex {
		c.String(200, "User-agent: *\nDisallow: /\n")
		return
	}
	c.String(200, "User-agent: *\nAllow: /\nAllow: /api/public/links/*/images/\nDisallow: /api/\nSitemap: "+a.shopBase(c, link)+"/sitemap.xml\n")
}

// shopSitemap is sitemap.xml at a shop's own address: its home and each product's page, with the product's first photo.
func (a *App) shopSitemap(c *gin.Context, slug string) {
	ctx := c.Request.Context()
	link, co, open := a.openShop(ctx, slug)
	if !open || link.NoIndex {
		fail(c, 404, "Not found")
		return
	}
	cat, err := a.shopCatalog(ctx, link, co, nil)
	if err != nil {
		dbError(c, err)
		return
	}
	base, e := a.shopBase(c, link), html.EscapeString
	var b strings.Builder
	b.WriteString(`<?xml version="1.0" encoding="UTF-8"?>` + "\n" + `<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:image="http://www.google.com/schemas/sitemap-image/1.1">` + "\n")
	b.WriteString("<url><loc>" + e(base+"/") + "</loc><changefreq>daily</changefreq><priority>1.0</priority></url>\n")
	for i, p := range cat.products {
		b.WriteString("<url><loc>" + e(base+"/p/"+p.ID) + "</loc>")
		if at := cat.rows[i].UpdatedAt; !at.IsZero() {
			b.WriteString("<lastmod>" + at.UTC().Format(time.DateOnly) + "</lastmod>")
		}
		if len(p.Images) > 0 {
			b.WriteString("<image:image><image:loc>" + e(shopImage(base, link, p.Images[0])) + "</image:loc></image:image>")
		}
		b.WriteString("</url>\n")
	}
	b.WriteString("</urlset>\n")
	c.Header("Content-Type", "application/xml; charset=utf-8")
	c.Header("Cache-Control", "public, max-age=3600")
	c.String(200, b.String())
}

// openShop is the shopping link a key names, and its company, while it is open to visitors.
func (a *App) openShop(ctx context.Context, key string) (Link, Company, bool) {
	var link Link
	var co Company
	filter := linkFilter(key)
	if filter == nil || a.db.Collection("links").FindOne(ctx, merge(filter, bson.M{"type": "shop"})).Decode(&link) != nil || link.state(time.Now()) != "active" {
		return link, co, false
	}
	if has, err := a.companyHas(ctx, link.TenantID, "links"); err != nil || !has {
		return link, co, false
	}
	return link, co, a.readCompany(ctx, link.TenantID, &co) == nil
}
