<script lang="ts">
 import { ArrowRight, Plus, ShoppingBag, ShoppingBasket, Store, Tag } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import ListingCard from './ListingCard.svelte';
 import { findListings } from './api';
 import { visible } from './visible';
 import type { Listing, ShopHost } from './types';
 // The AnnexOne Shop on the app's home page: its navigation (Browse, Selling, Buying, List a product) and what is trending, so every
 // business sees the shop's products without looking for it. The listings load when the strip scrolls near the screen.
 let {host}:{host:ShopHost}=$props();
 let listings=$state<Listing[]|undefined>();let total=$state(0);
 async function load(){try{const r=await findListings({sort:'trending',limit:10});listings=r.rows;total=r.total}catch{listings=[]}}
 const links=[['/shop','Browse',Store],['/shop?tab=selling','Selling',Tag],['/shop?tab=buying','Buying',ShoppingBag]] as const;
</script>

<section class="grid gap-4 rounded-2xl border bg-white p-4 sm:p-5 dark:bg-card" use:visible={{fn:load}} aria-labelledby="shop-strip-title">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <div class="flex min-w-0 items-center gap-3"><span class="grid size-10 shrink-0 place-items-center rounded-xl bg-black text-white"><ShoppingBasket class="size-5"/></span>
   <div class="min-w-0"><h2 id="shop-strip-title" class="font-semibold">AnnexOne Shop</h2><p class="label text-sm">Products from every business on AnnexOne{total?` · ${total.toLocaleString('en-IN')} listed`:''}</p></div></div>
  <nav class="flex flex-wrap items-center gap-1.5" aria-label="AnnexOne Shop">
   {#each links as [href,label,Icon] (href)}<Button size="sm" variant="outline" {href}><Icon data-icon="inline-start"/>{label}</Button>{/each}
   {#if host.canSell}<Button size="sm" href="/shop/new"><Plus data-icon="inline-start"/>List a product</Button>{/if}
  </nav>
 </div>
 {#if listings===undefined}<div class="flex gap-3 overflow-hidden">{#each Array(4) as _,k (k)}<div class="aspect-[3/4] w-40 shrink-0 animate-pulse rounded-xl bg-muted sm:w-48"></div>{/each}</div>
 {:else if listings.length}
  <ul class="no-scrollbar -mx-1 flex snap-x gap-3 overflow-x-auto px-1 pb-1">
   {#each listings as l (l.id)}<li class="w-40 shrink-0 snap-start sm:w-48"><ListingCard listing={l}/></li>{/each}
   {#if total>listings.length}<li class="w-40 shrink-0 snap-start sm:w-48"><a href="/shop" class="grid h-full place-items-center rounded-xl border border-dashed p-4 text-center text-sm font-medium transition hover:border-black hover:bg-muted/50"><span class="grid justify-items-center gap-2"><ArrowRight class="size-5"/>See all {total.toLocaleString('en-IN')}</span></a></li>{/if}
  </ul>
 {:else}<p class="label rounded-lg border border-dashed py-6 text-center text-sm">Nothing on the shop yet.{host.canSell?' Be the first to list a product.':''}</p>{/if}
</section>
