package app

import (
	"context"
	"strings"
)

// ProductSell is how a product shows to buyers on shopping links: a description in parts (text, or text beside one of
// the product's photos) and variants, each a touch, weight or price a buyer picks (priced by weight, a piece or fixed,
// with quantity prices; sellparts.go). NoLinks keeps the product off every shopping link (they show it by default).
// Photos is kept as products saved it before.
type ProductSell struct {
	NoLinks bool `bson:"nol,omitempty" json:"noLinks,omitempty"`
	// PiecePaise is the product's price a piece on retail links, taxes included; a variant priced a piece wins over it.
	PiecePaise int64             `bson:"pc_p,omitempty" json:"piecePaise,omitempty"`
	Blocks     []SellBlock       `bson:"blks,omitempty" json:"blocks,omitempty"`
	Variants   []SellVariant     `bson:"vars,omitempty" json:"variants,omitempty"`
	Photos     map[string]string `bson:"photos,omitempty" json:"photos,omitempty"`
}

// cleanSell tidies and checks a product's shopping-link settings; nothing set is none.
// Its description's photos must be the company's own (validImages).
func (a *App) cleanSell(ctx context.Context, tid string, in *ProductSell) (*ProductSell, error) {
	if in == nil {
		return nil, nil
	}
	blocks, images, err := cleanBlocks(in.Blocks)
	if err != nil {
		return nil, businessError(err.Error())
	}
	if len(in.Variants) > 20 {
		return nil, businessError("A product shows up to 20 variants")
	}
	if err = cleanVariants(in.Variants); err != nil {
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
	if in.PiecePaise < 0 || in.PiecePaise > maxMoney {
		return nil, businessError("The RS price (retail site) a piece is outside the supported range")
	}
	out := &ProductSell{NoLinks: in.NoLinks, PiecePaise: in.PiecePaise, Blocks: blocks, Variants: in.Variants, Photos: photos}
	if len(out.Blocks) == 0 {
		out.Blocks = nil
	}
	if len(out.Variants) == 0 {
		out.Variants = nil
	}
	if len(out.Photos) == 0 {
		out.Photos = nil
	}
	if !out.NoLinks && out.PiecePaise == 0 && out.Blocks == nil && out.Variants == nil && out.Photos == nil {
		return nil, nil
	}
	return out, nil
}
