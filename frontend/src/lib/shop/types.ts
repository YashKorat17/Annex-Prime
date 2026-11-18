// The AnnexOne Shop's data, as its API (backend/internal/shop) sends it. Weights are milligrams, money paise, touch and wastage
// hundredths of a percent (9250 = 92.50%).
export interface Variant { id: string; name: string; touchBps: number; wastageBps: number; ratePaise: number; weightMg: number; pricePaise: number; minQty: number; inStock: boolean }
export interface Stats { views: number; searches: number; orders: number; ratings: number }
export interface Listing {
 id: string; sellerId: string; sellerName: string; sellerCity?: string; verified: boolean; productId?: string;
 title: string; description: string; category: string; metal: string; images: string[]; variants: Variant[]; active: boolean;
 stats: Stats; average: number; fromPaise: number; createdAt: string; updatedAt: string;
}
export interface Rating { id: string; listingId: string; buyerName: string; stars: number; text: string; at: string }
export interface ListingPage { listing: Listing; ratings: Rating[]; mine: boolean }
export type OrderStatus = 'placed' | 'accepted' | 'shipped' | 'received' | 'rejected' | 'cancelled';
export interface OrderLine { variantId: string; name: string; touchBps: number; wastageBps: number; ratePaise: number; weightMg: number; unitPaise: number; qty: number; amountPaise: number }
export interface Order {
 id: string; code: string; listingId: string; title: string; image?: string; metal?: string; sellerId: string; sellerName: string; buyerId: string; buyerName: string; buyerCity?: string;
 placedBy?: string; lines: OrderLine[]; totalPaise: number; note?: string; status: OrderStatus; reason?: string; rated?: number;
 history: { status: OrderStatus; at: string; by?: string }[]; createdAt: string; updatedAt: string;
}
export type ListingInput = Pick<Listing, 'title' | 'description' | 'category' | 'metal' | 'images' | 'variants' | 'active'> & { productId?: string };

// The sorts the API knows (rank.go); Verified listings always come first.
export const sorts = [['trending', 'Trending'], ['ordered', 'Most ordered'], ['rating', 'Top rated'], ['viewed', 'Most viewed'], ['searched', 'Most searched'], ['new', 'New arrivals']] as const;
export type Sort = (typeof sorts)[number][0];

// Mirrors the API's unitPaise: a fixed price, else fine (weight × (touch + wastage)) at the rate a gram of fine, or weight × rate with no
// touch. 0 is price on request.
export function unitPaise(v: Pick<Variant, 'pricePaise' | 'weightMg' | 'ratePaise' | 'touchBps' | 'wastageBps'>) {
 if (v.pricePaise > 0) return v.pricePaise;
 if (v.weightMg <= 0 || v.ratePaise <= 0) return 0;
 if (v.touchBps <= 0) return Math.round(v.weightMg * v.ratePaise / 1000);
 return Math.round(Math.round(v.weightMg * (v.touchBps + v.wastageBps) / 10000) * v.ratePaise / 1000);
}
export const blankVariant = (): Variant => ({ id: '', name: '', touchBps: 0, wastageBps: 0, ratePaise: 0, weightMg: 0, pricePaise: 0, minQty: 0, inStock: true });

// Who may move an order where, as the API's moves say.
export const statusLabels: Record<OrderStatus, string> = { placed: 'Placed', accepted: 'Accepted', shipped: 'Shipped', received: 'Received', rejected: 'Turned down', cancelled: 'Cancelled' };
export const sellerMoves: Partial<Record<OrderStatus, OrderStatus[]>> = { placed: ['accepted', 'rejected'], accepted: ['shipped', 'rejected'] };
export const buyerMoves: Partial<Record<OrderStatus, OrderStatus[]>> = { placed: ['cancelled'], accepted: ['received'], shipped: ['received'] };
export const moveLabels: Record<OrderStatus, string> = { placed: 'Place', accepted: 'Accept', shipped: 'Mark shipped', received: 'Mark received', rejected: 'Turn down', cancelled: 'Cancel order' };

// What the shop needs from the app it runs in (host.ts makes it from AnnexOne's workspace). Swapping that one file moves the shop.
export interface ShopProductSeed { id: string; name: string; category: string; metal: string; images: string[]; notes: string; wastageBps: number; touches: number[]; imitation: boolean }
export interface ShopHost {
 companyId: string; root: boolean; canSell: boolean; canBuy: boolean;
 categories: string[]; metals: string[]; metal: string;
 // The business's own products, to list one in a click, and a photo of one as bytes, to copy onto the shop.
 products: ShopProductSeed[]; productImage: (id: string) => Promise<Blob>;
 // Grows when the app hears shop news (an order, a rating) for this business, so open pages reload.
 news: () => number;
 query: (key: string) => string | null; navigate: (to: string, replace?: boolean) => void;
}
