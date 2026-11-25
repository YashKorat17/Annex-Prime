<script lang="ts">
 import { Hash, Search, Store } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import Avatar from '$lib/components/posts/Avatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import MartGrid from './MartGrid.svelte';
 import MartViewer from './MartViewer.svelte';
 import { martFeed, martHome, martLogo, martPath, martSearch } from '$lib/mart';
 import { go, route } from '$lib/router.svelte';
 import type { BusinessCard, Post, TagCount } from '$lib/posts.svelte';
 // /explore: search a business by name, @handle or city (#hashtag opens its page); without a search, the hashtags in use, the
 // businesses with public profiles (most followed first) and a grid of every post and reel, newest first.
 let q = $derived(route.query.get('q')?.trim() ?? '');
 let typed = $state(route.query.get('q') ?? '');
 let businesses = $state<BusinessCard[]>([]); let tags = $state<TagCount[]>([]); let found = $state<BusinessCard[] | null>(null);
 let items = $state<Post[]>([]); let next = $state(''); let loaded = $state(false); let error = $state(''); let open = $state<Post | null>(null); let more = $state(false);
 $effect(() => { document.title = q ? `${q} · AnnexMart` : 'Explore · AnnexMart'; });
 $effect(() => { martHome().then(h => { businesses = h.businesses; tags = h.tags; }).catch(e => error = (e as Error).message); martFeed().then(f => { items = f.items; next = f.next; }).catch(e => error = (e as Error).message).finally(() => loaded = true); });
 $effect(() => { const t = q; found = null; if (t) martSearch(t).then(b => found = b).catch(e => error = (e as Error).message); });
 function search(e: SubmitEvent) { e.preventDefault(); const t = typed.trim(); if (t.startsWith('#') && t.length > 1) go(martPath(`/tags/${encodeURIComponent(t.slice(1).toLowerCase())}`)); else go(t ? `${martPath('/explore')}?q=${encodeURIComponent(t)}` : martPath('/explore')); }
 async function loadMore() { if (!next || more) return; more = true; try { const f = await martFeed({ before: next }); items = [...items, ...f.items]; next = f.next; } catch (e) { error = (e as Error).message; } finally { more = false; } }
</script>
<div class="mx-auto grid max-w-5xl gap-6 px-3 py-4 sm:px-6 sm:py-8">
 <form class="relative max-w-xl" onsubmit={search}><Search class="text-muted-foreground absolute top-1/2 left-3 size-4 -translate-y-1/2"/><Input class="h-11 rounded-xl bg-muted pl-9 text-base" bind:value={typed} placeholder="Search a business, @handle, city or #hashtag" aria-label="Search AnnexMart"/></form>
 {#if error}<p class="text-destructive">{error}</p>{/if}
 {#if q}
  <section aria-label="Businesses found"><h1 class="mb-3 font-semibold">Businesses for “{q}”</h1>
   {#if !found}<p class="label">Searching…</p>
   {:else if !found.length}<p class="label py-10 text-center"><Store class="mx-auto mb-2 size-6"/>No public business by that name, handle or city.</p>
   {:else}<ul class="grid gap-1">{#each found as b (b.id)}<li><a href={martPath(`/${b.slug}`)} class="hover:bg-muted flex items-center gap-3 rounded-lg p-2"><Avatar name={b.name} src={martLogo(b.slug, b.logo)} size={48}/><span class="min-w-0"><span class="flex items-center gap-1 truncate font-semibold" translate="no">{b.slug}{#if b.verified}<Verified/>{/if}</span><span class="label block truncate text-sm" translate="no">{b.name}{b.city ? ` · ${b.city}` : ''}{b.followers ? ` · ${b.followers} follower${b.followers === 1 ? '' : 's'}` : ''}</span></span></a></li>{/each}</ul>{/if}
  </section>
 {:else}
  {#if tags.length}<section aria-label="Trending hashtags" class="flex flex-wrap gap-1.5">{#each tags as t (t.tag)}<a href={martPath(`/tags/${encodeURIComponent(t.tag)}`)} class="hover:bg-muted inline-flex items-center gap-0.5 rounded-full border px-3 py-1.5 text-sm"><Hash class="size-3.5"/><span translate="no">{t.tag}</span><span class="opacity-60">{t.n}</span></a>{/each}</section>{/if}
  {#if businesses.length}<section aria-label="Businesses"><h2 class="mb-3 font-semibold">Businesses</h2>
   <ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">{#each businesses as b (b.id)}<li><a href={martPath(`/${b.slug}`)} class="hover:bg-muted grid justify-items-center gap-2 rounded-xl border p-4 text-center"><Avatar name={b.name} src={martLogo(b.slug, b.logo)} size={72} ring="new"/><span class="flex max-w-full items-center gap-1 truncate text-sm font-semibold" translate="no">{b.name}{#if b.verified}<Verified/>{/if}</span><span class="label truncate text-xs" translate="no">@{b.slug}{b.city ? ` · ${b.city}` : ''}</span></a></li>{/each}</ul>
  </section>{/if}
  <section aria-label="Posts and reels">
   {#if !loaded}<p class="label">Loading…</p>{:else if items.length}<MartGrid {items} open={p => open = p}/>{/if}
   {#if next}<div class="grid justify-items-center py-4"><Button variant="outline" disabled={more} onclick={loadMore}>{more ? 'Loading…' : 'Show more'}</Button></div>{/if}
  </section>
 {/if}
</div>
{#if open}<MartViewer post={open} close={() => open = null}/>{/if}
