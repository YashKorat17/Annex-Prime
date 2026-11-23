import { myListings, saveListing, uploadPhoto } from './api';
import { shrink } from './host';
import type { Listing, ListingInput } from './types';
import type { ERPRecord } from '$lib/types';
import type { WorkspaceStore } from '$lib/workspace.svelte';

// A product listed on the AnnexOne Shop from its own form (Links & Shop: sell.shop) keeps one listing in step with it, found by the
// listing's productId: its name, category, metal, photos, description and variants. Unticked, the listing is paused, never deleted,
// so its views, orders and ratings stay. The product's photos go up to the shop once each; the product keeps which shop photo is
// which (sell.photos), saved once more when a photo went up. Answers what happened, or '' when there was nothing to do.
const listingInput = (l: Listing): ListingInput => ({ title: l.title, description: l.description, blocks: l.blocks ?? [], category: l.category, metal: l.metal, images: l.images, variants: l.variants, active: l.active, productId: l.productId ?? '' });

export async function syncListing(store: WorkspaceStore, product: ERPRecord): Promise<string> {
 const sell = product.sell;
 const listing = (await myListings()).find(l => l.productId === product.id);
 if (!sell?.shop) {
  if (!listing?.active) return '';
  await saveListing(listing.id, { ...listingInput(listing), active: false });
  return `${product.name} is paused on the AnnexOne Shop`;
 }
 const photos = { ...sell.photos };
 let added = false;
 const own = [...product.images, ...(sell.blocks ?? []).map(b => b.image ?? '')].filter(Boolean);
 for (const id of new Set(own)) {
  if (photos[id]) continue;
  const r = await fetch(`/api/images/${encodeURIComponent(id)}`, { credentials: 'same-origin' });
  if (!r.ok) throw new Error('A product photo could not be read for the AnnexOne Shop');
  const blob = await r.blob();
  photos[id] = await uploadPhoto(await shrink(new File([blob], 'photo', { type: blob.type || 'image/jpeg' })));
  added = true;
 }
 const input: ListingInput = {
  title: product.name, description: '', category: product.category, metal: product.metal, productId: product.id, active: true,
  images: product.images.map(id => photos[id]).filter(Boolean).slice(0, 8),
  blocks: (sell.blocks ?? []).map(b => ({ text: b.text, image: b.image ? photos[b.image] : undefined })),
  variants: sell.variants ?? [],
 };
 const reply = await saveListing(listing?.id ?? '', input);
 // The shop gave new variants their IDs; the product's own keep theirs, so only the photos need saving back.
 if (added) await store.update({ ...product, sell: { ...sell, photos } });
 return reply.message;
}
