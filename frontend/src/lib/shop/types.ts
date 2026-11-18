// The AnnexOne Shop's data, as its API (backend/internal/shop) sends it. Weights are milligrams, money paise, touch and wastage
// hundredths of a percent (9250 = 92.50%).
// A rate is for a gram ('g', also ''), a kilogram or a piece; a piece's rate is its price whatever it weighs, so its weight may be left out.
export type RateUnit = '' | 'g' | 'kg' | 'pc';
export const rateUnits: [RateUnit, string][] = [['g', 'a gram'], ['kg', 'a kg'], ['pc', 'a piece']];
// From minQty pieces on, the variant costs this wastage and rate (0: its own rate).
export interface Tier { minQty: number; wastageBps: number; ratePaise: number }
export interface Variant { id: string; name: string; touchBps: number; wastageBps: number; ratePaise: number; rateUnit: RateUnit; tiers: Tier[] | null; weightMg: number; pricePaise: number; minQty: number; inStock: boolean }
// One part of a description: text, or text beside a photo.
export interface Block { text: string; image?: string }
export interface Stats { views: number; searches: number; orders: number; ratings: number }
export interface Listing {
 id: string; sellerId: string; sellerName: string; sellerCity?: string; verified: boolean; productId?: string;
 title: string; description: string; blocks: Block[]; category: string; metal: string; images: string[]; variants: Variant[]; active: boolean;
 stats: Stats; average: number; fromPaise: number; createdAt: string; updatedAt: string;
}
export interface Rating { id: string; listingId: string; buyerName: string; stars: number; text: string; at: string }
export interface ListingPage { listing: Listing; ratings: Rating[]; mine: boolean }
export type OrderStatus = 'placed' | 'accepted' | 'shipped' | 'received' | 'rejected' | 'cancelled';
export interface OrderLine { variantId: string; name: string; touchBps: number; wastageBps: number; ratePaise: number; rateUnit?: RateUnit; weightMg: number; unitPaise: number; qty: number; amountPaise: number }
export interface Order {
 id: string; code: string; listingId: string; title: string; image?: string; metal?: string; sellerId: string; sellerName: string; buyerId: string; buyerName: string; buyerCity?: string;
 placedBy?: string; lines: OrderLine[]; totalPaise: number; note?: string; status: OrderStatus; reason?: string; rated?: number;
 history: { status: OrderStatus; at: string; by?: string }[]; createdAt: string; updatedAt: string;
}
export type ListingInput = Pick<Listing, 'title' | 'description' | 'blocks' | 'category' | 'metal' | 'images' | 'variants' | 'active'> & { productId?: string };

// The sorts the API knows (rank.go); Verified listings always come first.
export const sorts = [['trending', 'Trending'], ['ordered', 'Most ordered'], ['rating', 'Top rated'], ['viewed', 'Most viewed'], ['searched', 'Most searched'], ['new', 'New arrivals']] as const;
export type Sort = (typeof sorts)[number][0];

type Priced = Pick<Variant, 'pricePaise' | 'weightMg' | 'ratePaise' | 'touchBps' | 'wastageBps'> & { rateUnit?: RateUnit; tiers?: Tier[] | null };
// Mirrors the API's at: the wastage and rate of the highest tier an order of qty pieces reaches.
export function at<T extends Priced>(v: T, qty: number): T {
 let best = 0, out = v;
 for (const t of v.tiers ?? []) if (t.minQty > best && qty >= t.minQty) { best = t.minQty; out = { ...out, wastageBps: t.wastageBps, ratePaise: t.ratePaise > 0 ? t.ratePaise : v.ratePaise }; }
 return out;
}
// Mirrors the API's unitPaise: a fixed price; a piece's rate; else fine (weight × (touch + wastage)) at the rate a gram or kilogram of
// fine, or weight × rate with no touch. 0 is price on request (no rate, or no weight on a weight rate).
export function unitPaise(v: Priced) {
 if (v.pricePaise > 0) return v.pricePaise;
 if (v.ratePaise <= 0) return 0;
 if (v.rateUnit === 'pc') return v.ratePaise;
 if (v.weightMg <= 0) return 0;
 const per = v.rateUnit === 'kg' ? 1_000_000 : 1000;
 if (v.touchBps <= 0) return Math.round(v.weightMg * v.ratePaise / per);
 return Math.round(Math.round(v.weightMg * (v.touchBps + v.wastageBps) / 10000) * v.ratePaise / per);
}
export const unitLabel = (u: RateUnit | undefined) => u === 'kg' ? 'kg' : u === 'pc' ? 'piece' : 'g';
export const blankVariant = (): Variant => ({ id: '', name: '', touchBps: 0, wastageBps: 0, ratePaise: 0, rateUnit: '', tiers: [], weightMg: 0, pricePaise: 0, minQty: 0, inStock: true });

// Who may move an order where, as the API's moves say.
export const statusLabels: Record<OrderStatus, string> = { placed: 'Placed', accepted: 'Accepted', shipped: 'Shipped', received: 'Received', rejected: 'Turned down', cancelled: 'Cancelled' };
export const sellerMoves: Partial<Record<OrderStatus, OrderStatus[]>> = { placed: ['accepted', 'rejected'], accepted: ['shipped', 'rejected'] };
export const buyerMoves: Partial<Record<OrderStatus, OrderStatus[]>> = { placed: ['cancelled'], accepted: ['received'], shipped: ['received'] };
export const moveLabels: Record<OrderStatus, string> = { placed: 'Place', accepted: 'Accept', shipped: 'Mark shipped', received: 'Mark received', rejected: 'Turn down', cancelled: 'Cancel order' };

// What the shop needs from the app it runs in (host.ts makes it from AnnexOne's workspace). Swapping that one file moves the shop.
export interface ShopProductSeed { id: string; name: string; category: string; metal: string; images: string[]; notes: string; wastageBps: number; touches: number[]; imitation: boolean }
export interface ShopHost {
 // What the person said on their first visit: the categories they need, which the shop opens on; buyer, seller or both.
 interests: string[]; side: 'buyer' | 'seller' | 'both' | '';
 companyId: string; root: boolean; canSell: boolean; canBuy: boolean;
 categories: string[]; metals: string[]; metal: string;
 // The business's own products, to list one in a click, and a photo of one as bytes, to copy onto the shop.
 products: ShopProductSeed[]; productImage: (id: string) => Promise<Blob>;
 // Grows when the app hears shop news (an order, a rating) for this business, so open pages reload.
 news: () => number;
 query: (key: string) => string | null; navigate: (to: string, replace?: boolean) => void;
}
