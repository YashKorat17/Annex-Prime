<script lang="ts">
 import { BadgeCheck, Gem, MapPin, ShoppingBag } from '@lucide/svelte';
 import Stars from './Stars.svelte';
 import { imageUrl } from './api';
 import { count, money } from './format';
 import type { Listing } from './types';
 // One listing in a row or grid: its first photo, the Verified badge, title, seller, price from, rating and orders.
 let {listing:l,rank}:{listing:Listing;rank?:number}=$props();
</script>
<a href={`/shop/${l.id}`} class="group grid h-full min-w-0 content-start overflow-hidden rounded-xl border bg-white transition hover:-translate-y-0.5 hover:shadow-md focus-visible:outline-2 dark:bg-card">
 <div class="relative aspect-[4/3] overflow-hidden bg-muted">
  {#if l.images[0]}<img src={imageUrl(l.images[0],true)} alt={l.title} loading="lazy" decoding="async" class="size-full object-cover transition duration-300 group-hover:scale-105"/>
  {:else}<div class="grid size-full place-items-center text-muted-foreground/50"><Gem class="size-10"/></div>{/if}
  {#if l.verified}<span class="absolute top-2 left-2 inline-flex items-center gap-1 rounded-full bg-black/85 px-2 py-0.5 text-[11px] font-semibold text-white backdrop-blur"><BadgeCheck class="size-3.5 text-sky-300"/>Verified</span>{/if}
  {#if rank}<span class="absolute top-2 right-2 grid size-6 place-items-center rounded-full bg-white/90 text-xs font-bold tabular-nums shadow">{rank}</span>{/if}
  {#if !l.active}<span class="absolute bottom-2 left-2 rounded bg-amber-500 px-1.5 py-0.5 text-[11px] font-semibold text-black">Paused</span>{/if}
 </div>
 <div class="grid gap-1 p-3">
  <p class="label truncate text-xs">{[l.category,l.metal].filter(Boolean).join(' · ')||'Listing'}</p>
  <h3 class="line-clamp-2 leading-snug font-semibold">{l.title}</h3>
  <p class="label flex min-w-0 items-center gap-1 truncate text-xs"><MapPin class="size-3 shrink-0"/><span class="truncate">{l.sellerName}{l.sellerCity?` · ${l.sellerCity}`:''}</span></p>
  <div class="mt-1 flex flex-wrap items-center justify-between gap-x-2 gap-y-1">
   <span class="font-semibold tabular-nums">{l.fromPaise?`from ${money(l.fromPaise)}`:'Price on request'}</span>
   <span class="label inline-flex items-center gap-1 text-xs">{#if l.stats.ratings}<Stars value={l.average} size="size-3"/>{l.average.toFixed(1)}{:else}No ratings{/if}</span>
  </div>
  {#if l.stats.orders}<p class="label inline-flex items-center gap-1 text-xs"><ShoppingBag class="size-3"/>{count(l.stats.orders,'order')}</p>{/if}
 </div>
</a>
