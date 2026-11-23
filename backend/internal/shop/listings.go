package shop

import (
	"context"
	"fmt"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Limits of what a listing holds.
const (
	maxVariants = 20
	maxImages   = 8
	maxMoney    = int64(1_000_000_000_000) // ₹1,000 crore
	maxWeight   = int64(100_000_000)       // 100 kg
)

// page reads limit (1–60, 24 unless asked) and offset (up to 10,000).
func page(c *gin.Context) (limit, offset int64, good bool) {
	limit, offset = 24, 0
	if raw := c.Query("limit"); raw != "" {
		n, err := strconv.ParseInt(raw, 10, 64)
		if err != nil || n < 1 || n > 60 {
			fail(c, 400, "Limit must be 1–60")
			return 0, 0, false
		}
		limit = n
	}
	if raw := c.Query("offset"); raw != "" {
		n, err := strconv.ParseInt(raw, 10, 64)
		if err != nil || n < 0 || n > 10000 {
			fail(c, 400, "Offset must be 0–10,000")
			return 0, 0, false
		}
		offset = n
	}
	return limit, offset, true
}

// words is a search's filter: every word must be in the title, description, category, metal or seller's name.
func words(q string) bson.A {
	var all bson.A
	for i, w := range strings.Fields(q) {
		if i == 8 { // ponytail: eight words narrow enough; regex scans grow with each
			break
		}
		re := bson.Regex{Pattern: regexp.QuoteMeta(w), Options: "i"}
		all = append(all, bson.M{"$or": bson.A{bson.M{"title": re}, bson.M{"desc": re}, bson.M{"blks.text": re}, bson.M{"cat": re}, bson.M{"metal": re}, bson.M{"seller_n": re}}})
	}
	return all
}

// listListings: GET /listings, the shop, best first by the sort asked for (rank.go). A search counts toward "searched"
// and trending for what its first page shows.
// ponytail: words match by regex over active listings, fine for thousands; move to a text or search index past that.
func (s *Service) listListings(c *gin.Context) {
	limit, offset, good := page(c)
	if !good {
		return
	}
	v := s.host.Viewer(c)
	filter := bson.M{"act": true}
	q := strings.TrimSpace(c.Query("q"))
	if len(q) > 100 {
		fail(c, 400, "Search with up to 100 characters")
		return
	}
	if q != "" {
		filter["$and"] = words(q)
	}
	for param, field := range map[string]string{"category": "cat", "metal": "metal", "seller": "seller"} {
		if val := strings.TrimSpace(c.Query(param)); val != "" {
			filter[field] = val
		}
	}
	// cats: any of several categories (a person's interests from their first visit), comma separated.
	if raw := strings.TrimSpace(c.Query("cats")); raw != "" && c.Query("category") == "" {
		var cats []string
		for _, cat := range strings.Split(raw, ",") {
			if cat = strings.TrimSpace(cat); cat != "" && len(cats) < 30 {
				cats = append(cats, cat)
			}
		}
		if len(cats) > 0 {
			filter["cat"] = bson.M{"$in": cats}
		}
	}
	if c.Query("verified") == "1" {
		filter["ver"] = true
	}
	ctx := c.Request.Context()
	total, err := s.col("listings").CountDocuments(ctx, filter)
	if err != nil {
		dbFail(c, err)
		return
	}
	cur, err := s.col("listings").Find(ctx, filter, options.Find().SetSort(sortBy(c.Query("sort"))).SetSkip(offset).SetLimit(limit))
	if err != nil {
		dbFail(c, err)
		return
	}
	rows := []Listing{}
	if err = cur.All(ctx, &rows); err != nil {
		dbFail(c, err)
		return
	}
	if q != "" && offset == 0 && len(rows) > 0 {
		var ids []string
		for _, l := range rows {
			if l.Seller != v.CompanyID {
				ids = append(ids, l.ID)
			}
		}
		if len(ids) > 0 {
			if _, err = s.col("listings").UpdateMany(ctx, bson.M{"_id": bson.M{"$in": ids}}, bson.M{"$inc": bson.M{"st.s": 1, "hot": heat(heatSearch, time.Now())}}); err != nil {
				dbFail(c, err)
				return
			}
		}
	}
	for i := range rows {
		rows[i] = shown(rows[i])
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d listings", total), "data": rows, "total": total})
}

// myListings: GET /mine, the business's own listings, paused ones too, last changed first.
func (s *Service) myListings(c *gin.Context) {
	v := s.host.Viewer(c)
	ctx := c.Request.Context()
	cur, err := s.col("listings").Find(ctx, bson.M{"seller": v.CompanyID}, options.Find().SetSort(bson.D{{Key: "u_at", Value: -1}}).SetLimit(500))
	if err != nil {
		dbFail(c, err)
		return
	}
	rows := []Listing{}
	if err = cur.All(ctx, &rows); err != nil {
		dbFail(c, err)
		return
	}
	for i := range rows {
		rows[i] = shown(rows[i])
	}
	ok(c, 200, fmt.Sprintf("%d listings", len(rows)), rows)
}

// ListingPage is one listing as its page shows it.
type ListingPage struct {
	Listing Listing  `json:"listing"`
	Ratings []Rating `json:"ratings"`
	Mine    bool     `json:"mine"`
}

// getListing: GET /listings/:id. Another business opening it counts one view a day toward "viewed" and trending; a paused
// listing opens only for its seller.
func (s *Service) getListing(c *gin.Context) {
	v, ctx, id := s.host.Viewer(c), c.Request.Context(), c.Param("id")
	var l Listing
	if err := s.col("listings").FindOne(ctx, bson.M{"_id": id}).Decode(&l); err != nil {
		dbFail(c, err)
		return
	}
	mine := l.Seller == v.CompanyID
	if !l.Active && !mine {
		fail(c, 404, "This listing is not on the AnnexOne Shop now")
		return
	}
	if !mine {
		now := time.Now().UTC()
		key := "v|" + l.ID + "|" + v.CompanyID + "|" + now.Format("2006-01-02")
		if _, err := s.col("seen").InsertOne(ctx, bson.M{"_id": key, "at": now}); err == nil {
			_, _ = s.col("listings").UpdateOne(ctx, bson.M{"_id": l.ID}, bson.M{"$inc": bson.M{"st.v": 1, "hot": heat(heatView, now)}})
			l.Stats.Views++
		} else if !mongo.IsDuplicateKeyError(err) {
			dbFail(c, err)
			return
		}
	}
	cur, err := s.col("ratings").Find(ctx, bson.M{"lst": l.ID}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(20))
	if err != nil {
		dbFail(c, err)
		return
	}
	ratings := []Rating{}
	if err = cur.All(ctx, &ratings); err != nil {
		dbFail(c, err)
		return
	}
	ok(c, 200, l.Title, ListingPage{Listing: shown(l), Ratings: ratings, Mine: mine})
}

// ListingInput is what a seller sends for a listing.
type ListingInput struct {
	ProductID   string    `json:"productId"`
	Title       string    `json:"title"`
	Description string    `json:"description"`
	Category    string    `json:"category"`
	Metal       string    `json:"metal"`
	Images      []string  `json:"images"`
	Blocks      []Block   `json:"blocks"`
	Variants    []Variant `json:"variants"`
	Active      *bool     `json:"active"`
}

// maxBlocks: parts of a description; each block's text runs to maxBlockText characters.
const (
	maxBlocks    = 20
	maxBlockText = 2000
	maxTiers     = 10
)

// clean checks a listing as a seller sent it and tidies it; the error is for the person.
func (s *Service) clean(ctx context.Context, v Viewer, in ListingInput) (ListingInput, error) {
	in.Title, in.Description = strings.Join(strings.Fields(in.Title), " "), strings.TrimSpace(in.Description)
	in.Metal, in.ProductID = strings.TrimSpace(in.Metal), strings.TrimSpace(in.ProductID)
	switch {
	case len(in.Title) < 2 || len(in.Title) > 160:
		return in, problem("Give the listing a title of 2–160 characters")
	case len(in.Blocks) == 0 && len(in.Description) > 4000:
		return in, problem("Keep the description under 4,000 characters")
	case len(in.Metal) > 40 || len(in.ProductID) > 64:
		return in, problem("The metal or product is not valid")
	case len(in.Images) > maxImages:
		return in, problem(fmt.Sprintf("A listing shows up to %d photos", maxImages))
	case len(in.Variants) < 1 || len(in.Variants) > maxVariants:
		return in, problem(fmt.Sprintf("Add 1–%d variants: each touch, weight or price a buyer can pick", maxVariants))
	}
	// The category is one of the host's list, in its spelling.
	if cat := strings.TrimSpace(in.Category); cat != "" {
		in.Category = ""
		if s.host.Categories != nil {
			for _, known := range s.host.Categories(ctx) {
				if strings.EqualFold(known, cat) {
					in.Category = known
				}
			}
		}
		if in.Category == "" {
			return in, problem("Choose a category from the list")
		}
	}
	// The description's blocks: text, or text with a photo. Their text is the description searches read.
	blocks, texts, blockImages, err := CleanBlocks(in.Blocks)
	if err != nil {
		return in, err
	}
	in.Blocks = blocks
	if len(blocks) > 0 {
		in.Description = strings.Join(texts, "\n\n")
		if len(in.Description) > maxBlocks*maxBlockText {
			return in, problem("The description is too long")
		}
	}
	// Photos, the listing's and the description's, must be ones this business put up on the shop.
	if all := uniq(append(slices.Clone(in.Images), blockImages...)); len(all) > 0 {
		n, err := s.col("images").CountDocuments(ctx, bson.M{"_id": bson.M{"$in": all}, "co": v.CompanyID})
		if err != nil {
			return in, err
		}
		if n != int64(len(all)) {
			return in, problem("A photo is missing; upload it again")
		}
		in.Images = uniq(in.Images)
	}
	if err := CleanVariants(in.Variants); err != nil {
		return in, err
	}
	return in, nil
}

// CleanBlocks tidies a description's parts and checks their length; it gives the parts kept, their text and their photos.
// The host's products use it too, for the description they show on links and the shop.
func CleanBlocks(in []Block) (blocks []Block, texts, images []string, err error) {
	if len(in) > maxBlocks {
		return nil, nil, nil, problem(fmt.Sprintf("A description has up to %d parts", maxBlocks))
	}
	blocks, texts, images = []Block{}, []string{}, []string{}
	for _, b := range in {
		b.Text, b.Image = strings.TrimSpace(b.Text), strings.TrimSpace(b.Image)
		if b.Text == "" && b.Image == "" {
			continue
		}
		if len(b.Text) > maxBlockText {
			return nil, nil, nil, problem(fmt.Sprintf("Keep each part of the description under %d characters", maxBlockText))
		}
		if b.Image != "" {
			images = append(images, b.Image)
		}
		if b.Text != "" {
			texts = append(texts, b.Text)
		}
		blocks = append(blocks, b)
	}
	return blocks, texts, images, nil
}

// CleanVariants tidies variants (names, IDs, units, quantity prices lowest first) and checks them; the error is for the
// person. The host's products use it too, for the prices they show on links and the shop.
func CleanVariants(vs []Variant) error {
	ids := map[string]bool{}
	for i := range vs {
		x := &vs[i]
		x.Name = strings.Join(strings.Fields(x.Name), " ")
		// A variant keeps its ID across edits, so orders still name it; a new or repeated one gets its own.
		if x.ID == "" || len(x.ID) > 64 || ids[x.ID] {
			x.ID = uuid.NewString()
		}
		ids[x.ID] = true
		switch {
		case x.Name == "" || len(x.Name) > 80:
			return problem("Name each variant in 1–80 characters, such as 92.5 touch · 10 g")
		case x.TouchBps < 0 || x.TouchBps > 10000 || x.WastageBps < 0 || x.WastageBps > 10000:
			return problem(x.Name + ": touch and wastage run 0–100%")
		case x.RatePaise < 0 || x.RatePaise > maxMoney || x.PricePaise < 0 || x.PricePaise > maxMoney:
			return problem(x.Name + ": the rate or price is outside the supported range")
		case x.WeightMg < 0 || x.WeightMg > maxWeight:
			return problem(x.Name + ": the weight is outside 0–100 kg")
		case x.MinQty < 0 || x.MinQty > 1_000_000:
			return problem(x.Name + ": the least order is outside the supported range")
		case x.RateUnit != "" && x.RateUnit != PerGram && x.RateUnit != PerKg && x.RateUnit != PerPiece:
			return problem(x.Name + ": a rate is a gram, a kilogram or a piece")
		case len(x.Tiers) > maxTiers:
			return problem(fmt.Sprintf("%s: up to %d quantity prices", x.Name, maxTiers))
		}
		if x.RateUnit == PerGram {
			x.RateUnit = "" // the default, as listings saved before units
		}
		// Quantity prices: each from a quantity above the least order, once, lowest first.
		seen := map[int64]bool{}
		for _, t := range x.Tiers {
			switch {
			case t.MinQty < 2 || t.MinQty > 1_000_000 || t.MinQty <= x.MinQty || seen[t.MinQty]:
				return problem(x.Name + ": each quantity price starts at its own quantity, above the least order")
			case t.WastageBps < 0 || t.WastageBps > 10000:
				return problem(x.Name + ": wastage runs 0–100%")
			case t.RatePaise < 0 || t.RatePaise > maxMoney:
				return problem(x.Name + ": a quantity rate is outside the supported range")
			}
			seen[t.MinQty] = true
		}
		slices.SortFunc(x.Tiers, func(a, b Tier) int { return int(a.MinQty - b.MinQty) })
	}
	return nil
}

func uniq(ids []string) []string {
	seen, out := map[string]bool{}, []string{}
	for _, id := range ids {
		if id != "" && !seen[id] {
			seen[id] = true
			out = append(out, id)
		}
	}
	return out
}

// mayList refuses a viewer who cannot sell.
func mayList(c *gin.Context, v Viewer) bool {
	if !v.CanSell || v.CompanyID == "" {
		fail(c, 403, "Your role does not allow listing on the AnnexOne Shop")
		return false
	}
	return true
}

// createListing: POST /listings. The root account's listings carry the Verified badge, so they always come first.
func (s *Service) createListing(c *gin.Context) {
	v := s.host.Viewer(c)
	if !mayList(c, v) {
		return
	}
	var in ListingInput
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Invalid listing")
		return
	}
	ctx := c.Request.Context()
	in, err := s.clean(ctx, v, in)
	if err != nil {
		dbFail(c, err)
		return
	}
	if n, e := s.col("listings").CountDocuments(ctx, bson.M{"seller": v.CompanyID}); e != nil {
		dbFail(c, e)
		return
	} else if n >= 500 { // ponytail: one business's 500 listings keep /mine one page; page it if sellers need more
		fail(c, 409, "A business lists up to 500 products on the AnnexOne Shop")
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	l := Listing{ID: uuid.NewString(), Seller: v.CompanyID, SellerName: v.CompanyName, SellerCity: v.City, Verified: v.Root, ProductID: in.ProductID,
		Title: in.Title, Description: in.Description, Blocks: in.Blocks, Category: in.Category, Metal: in.Metal, Images: in.Images, Variants: in.Variants,
		Active: in.Active == nil || *in.Active, Stars: bayes(0, 0), Hot: heat(heatView, now), CreatedAt: now, UpdatedAt: now}
	if _, err = s.col("listings").InsertOne(ctx, l); err != nil {
		dbFail(c, err)
		return
	}
	ok(c, 201, l.Title+" is on the AnnexOne Shop", shown(l))
}

// updateListing: PATCH /listings/:id, the seller's own. Its counts and ratings stay; the seller's name follows theirs now.
func (s *Service) updateListing(c *gin.Context) {
	v := s.host.Viewer(c)
	if !mayList(c, v) {
		return
	}
	var in ListingInput
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Invalid listing")
		return
	}
	ctx := c.Request.Context()
	in, err := s.clean(ctx, v, in)
	if err != nil {
		dbFail(c, err)
		return
	}
	set := bson.M{"title": in.Title, "desc": in.Description, "blks": in.Blocks, "cat": in.Category, "metal": in.Metal, "imgs": in.Images, "vars": in.Variants, "pro_id": in.ProductID,
		"seller_n": v.CompanyName, "seller_c": v.City, "u_at": time.Now().UTC().Truncate(time.Millisecond)}
	if in.Active != nil {
		set["act"] = *in.Active
	}
	var l Listing
	err = s.col("listings").FindOneAndUpdate(ctx, bson.M{"_id": c.Param("id"), "seller": v.CompanyID}, bson.M{"$set": set}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&l)
	if err != nil {
		dbFail(c, err)
		return
	}
	ok(c, 200, l.Title+" saved", shown(l))
}

// deleteListing: DELETE /listings/:id, the seller's own. Orders of it keep what was ordered.
func (s *Service) deleteListing(c *gin.Context) {
	v := s.host.Viewer(c)
	if !mayList(c, v) {
		return
	}
	res, err := s.col("listings").DeleteOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "seller": v.CompanyID})
	if err != nil {
		dbFail(c, err)
		return
	}
	if res.DeletedCount == 0 {
		fail(c, 404, "Not found on the AnnexOne Shop")
		return
	}
	ok(c, 200, "Taken off the AnnexOne Shop", nil)
}

// verifyListing: POST /listings/:id/verify {verified}, the root account alone: a Verified listing comes before every
// other in each sort.
func (s *Service) verifyListing(c *gin.Context) {
	v := s.host.Viewer(c)
	if !v.Root {
		fail(c, 404, "Not found")
		return
	}
	var in struct {
		Verified bool `json:"verified"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Say whether it is verified")
		return
	}
	var l Listing
	err := s.col("listings").FindOneAndUpdate(c.Request.Context(), bson.M{"_id": c.Param("id")}, bson.M{"$set": bson.M{"ver": in.Verified}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&l)
	if err != nil {
		dbFail(c, err)
		return
	}
	if in.Verified {
		s.notify(l.Seller, l.Title+" got the Verified badge on the AnnexOne Shop", "/shop/"+l.ID)
	}
	ok(c, 200, map[bool]string{true: l.Title + " is verified", false: l.Title + " is no longer verified"}[in.Verified], shown(l))
}
