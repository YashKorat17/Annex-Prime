import { api } from '$lib/api';
import { go, route } from '$lib/router.svelte';
import { canWrite, isImitation, settingsOf } from '$lib/types';
import type { WorkspaceStore } from '$lib/workspace.svelte';
import type { ShopHost } from './types';
// The one file where the AnnexOne Shop meets AnnexOne: the API transport it calls through, and what it reads of the workspace. To run the
// shop in an application of its own, rewrite this file there; the rest of lib/shop uses only it and the generic ui components.
export const call = api;
// Photos are made smaller in the browser before they go up (under 5 MB, 1600 px).
export { shrinkImage as shrink, thumbImage as thumb } from '$lib/api';
// Made once: each field reads the workspace when used, so pages follow it without the host being made again. Those who may change
// products sell on the shop, those who may take orders buy (the API decides the same from the role).
export function shopHost(store: WorkspaceStore): ShopHost {
 const role = () => store.user?.role ?? '';
 return {
  get interests() { return store.user?.intro?.categories ?? []; },
  get side() { return store.user?.intro?.side ?? ''; },
  get companyId() { return store.company.id; },
  get root() { return store.root; },
  get canSell() { return canWrite(role(), 'products'); },
  get canBuy() { return canWrite(role(), 'orders'); },
  get categories() { return store.categories; },
  get metals() { return settingsOf(store.company).metals.map(m => m.name); },
  get metal() { return store.metal; },
  get products() {
   const s = settingsOf(store.company);
   return store.records.filter(r => r.kind === 'products').map(p => ({ id: p.id, name: p.name, category: p.category, metal: p.metal, images: p.images, notes: p.notes, wastageBps: p.saleWastageBps,
    touches: [...new Set(p.stocks.filter(x => x.weightMg > 0).map(x => x.touchBps))].sort((a, b) => b - a), imitation: isImitation(s, p.metal) }));
  },
  // A product photo is the company's own (/api/images), so it is read here and uploaded again to the shop, which any business may open.
  productImage: async id => { const r = await fetch(`/api/images/${encodeURIComponent(id)}`, { credentials: 'same-origin' }); if (!r.ok) throw new Error('A product photo could not be read'); return r.blob(); },
  news: () => (store.changes.notices ?? 0) + (store.changes.shop ?? 0),
  query: k => route.query.get(k), navigate: (to, replace) => go(to, replace),
 };
}
