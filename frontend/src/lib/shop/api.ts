import { call } from './host';
import type { Listing, ListingInput, ListingPage, Order, OrderStatus, Sort } from './types';
// The AnnexOne Shop's API (backend/internal/shop), under /api/shop. Every reply is { message, data }.
type Reply<T> = { message: string; data: T; total?: number };
const base = '/shop';
export const imageUrl = (id: string) => `/api${base}/images/${encodeURIComponent(id)}`;
export interface Find { q?: string; category?: string; metal?: string; seller?: string; sort?: Sort; verified?: boolean; limit?: number; offset?: number }
export async function findListings(f: Find) {
 const p = new URLSearchParams();
 for (const [k, v] of Object.entries(f)) if (v !== undefined && v !== '' && v !== false) p.set(k, v === true ? '1' : String(v));
 const reply = await call<Reply<Listing[]>>(`${base}/listings?${p}`);
 return { rows: reply.data ?? [], total: reply.total ?? 0 };
}
export const openListing = async (id: string) => (await call<Reply<ListingPage>>(`${base}/listings/${encodeURIComponent(id)}`)).data;
export const myListings = async () => (await call<Reply<Listing[]>>(`${base}/mine`)).data ?? [];
export const saveListing = (id: string, input: ListingInput) => id ? call<Reply<Listing>>(`${base}/listings/${encodeURIComponent(id)}`, 'PATCH', input) : call<Reply<Listing>>(`${base}/listings`, 'POST', input);
export const removeListing = (id: string) => call<Reply<null>>(`${base}/listings/${encodeURIComponent(id)}`, 'DELETE');
export const verifyListing = (id: string, verified: boolean) => call<Reply<Listing>>(`${base}/listings/${encodeURIComponent(id)}/verify`, 'POST', { verified });
export async function uploadPhoto(file: Blob, name = 'photo.jpg') {
 const form = new FormData();
 form.append('file', file, name);
 return (await call<Reply<{ id: string }>>(`${base}/images`, 'POST', form)).data.id;
}
export const orders = async (side: 'buying' | 'selling') => (await call<Reply<Order[]>>(`${base}/orders?side=${side}`)).data ?? [];
export const placeOrder = (listingId: string, lines: { variantId: string; qty: number }[], note: string) => call<Reply<Order>>(`${base}/orders`, 'POST', { listingId, lines, note });
export const moveOrder = (id: string, status: OrderStatus, reason = '') => call<Reply<Order>>(`${base}/orders/${encodeURIComponent(id)}`, 'POST', { status, reason });
export const rateOrder = (id: string, stars: number, text: string) => call<Reply<Order>>(`${base}/orders/${encodeURIComponent(id)}/rate`, 'POST', { stars, text });
