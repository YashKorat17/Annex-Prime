package app

import (
	"context"
	"strings"

	"annexprime/backend/internal/shop"
)

// ProductSell is how a product shows to buyers, with the same parts as a listing on the AnnexOne Shop: a description in
// parts (text, or text beside one of the product's photos) and variants, each a touch, weight or price a buyer picks
// (priced by weight, a piece or fixed, with quantity prices). NoLinks keeps the product off every shopping link (they
// show it by default); Shop lists it on the AnnexOne Shop, where the web app keeps a listing made from it in step
// (the listing names the product, shop.Listing.ProductID). Photos maps the product's photos to their copies on the
// shop, so each goes up once.
type ProductSell struct {
	NoLinks  bool              `bson:"nol,omitempty" json:"noLinks,omitempty"`
	Shop     bool              `bson:"shop,omitempty" json:"shop,omitempty"`
	Blocks   []shop.Block      `bson:"blks,omitempty" json:"blocks,omitempty"`
	Variants []shop.Variant    `bson:"vars,omitempty" json:"variants,omitempty"`
	Photos   map[string]string `bson:"photos,omitempty" json:"photos,omitempty"`
}

// cleanSell tidies and checks a product's links and shop settings as the shop checks a listing; nothing set is none.
// Its description's photos must be the company's own (validImages).
func (a *App) cleanSell(ctx context.Context, tid string, in *ProductSell) (*ProductSell, error) {
	if in == nil {
		return nil, nil
	}
	blocks, _, images, err := shop.CleanBlocks(in.Blocks)
	if err != nil {
		return nil, businessError(err.Error())
	}
	if len(in.Variants) > 20 {
		return nil, businessError("A product shows up to 20 variants")
	}
	if err = shop.CleanVariants(in.Variants); err != nil {
		return nil, businessError(err.Error())
	}
	if err = a.validImages(ctx, tid, images); err != nil {
		return nil, err
	}
	photos := map[string]string{}
	for k, v := range in.Photos {
		if k = strings.TrimSpace(k); k != "" && len(k) <= 64 && len(v) <= 64 && v != "" && len(photos) < 40 {
			photos[k] = v
		}
	}
	out := &ProductSell{NoLinks: in.NoLinks, Shop: in.Shop, Blocks: blocks, Variants: in.Variants, Photos: photos}
	if len(out.Blocks) == 0 {
		out.Blocks = nil
	}
	if len(out.Variants) == 0 {
		out.Variants = nil
	}
	if len(out.Photos) == 0 {
		out.Photos = nil
	}
	if !out.NoLinks && !out.Shop && out.Blocks == nil && out.Variants == nil && out.Photos == nil {
		return nil, nil
	}
	return out, nil
}
