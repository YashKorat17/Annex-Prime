<script lang="ts">
 import { Hash, Store } from '@lucide/svelte';
 import Avatar from '$lib/components/posts/Avatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import MartGrid from './MartGrid.svelte';
 import MartViewer from './MartViewer.svelte';
 import { martHome, martSearch, martLogo } from '$lib/mart';
 import { route } from '$lib/router.svelte';
 import type { BusinessCard, Post, TagCount } from '$lib/posts.svelte';
 // /m: the AnnexMart directory. Businesses with public profiles (most followed first, or those a search finds), trending hashtags and the
 // hottest reels; every one opens to anyone.
 let reels=$state<Post[]>([]);let tags=$state<TagCount[]>([]);let businesses=$state<BusinessCard[]>([]);let error=$state('');let loaded=$state(false);let open=$state<Post|null>(null);
 let q=$derived(route.query.get('q')?.trim()??'');
 $effect(()=>{document.title=q?`${q} · AnnexMart`:'AnnexMart · Jewellery businesses, their reels and products'});
 $effect(()=>{const text=q;error='';(text?martSearch(text).then(b=>{businesses=b}):martHome().then(h=>{reels=h.reels;tags=h.tags;businesses=h.businesses})).catch(e=>error=(e as Error).message).finally(()=>loaded=true)});
</script>
<div class="grid gap-8">
 {#if !q}<section class="grid gap-2 text-center"><h1 class="text-3xl font-semibold">AnnexMart</h1><p class="label mx-auto max-w-xl">Gold, silver and jewellery businesses: their new designs as posts and reels, the products they show and how to reach them.</p></section>{/if}
 {#if error}<p class="text-destructive text-center">{error}</p>{/if}
 {#if tags.length&&!q}<section aria-label="Trending hashtags"><h2 class="mb-2 font-semibold">Trending</h2><div class="flex flex-wrap gap-1.5">{#each tags as t (t.tag)}<a href={`/m/tags/${encodeURIComponent(t.tag)}`} class="hover:bg-muted inline-flex items-center gap-0.5 rounded-full border px-2.5 py-1 text-sm"><Hash class="size-3.5"/><span translate="no">{t.tag}</span><span class="opacity-60">{t.n}</span></a>{/each}</div></section>{/if}
 <section aria-label="Businesses"><h2 class="mb-3 font-semibold">{q?`Businesses for “${q}”`:'Businesses'}</h2>
  {#if !loaded}<p class="label">Loading…</p>
  {:else}<ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">{#each businesses as b (b.id)}<li><a href={`/m/${b.slug}`} class="hover:bg-muted grid justify-items-center gap-2 rounded-lg border p-4 text-center"><Avatar name={b.name} src={martLogo(b.slug,b.logo)} size={64}/><span class="flex max-w-full items-center gap-1 truncate font-medium" translate="no">{b.name}{#if b.verified}<Verified/>{/if}</span><span class="label truncate text-xs" translate="no">@{b.slug}{b.city?` · ${b.city}`:''}</span>{#if b.followers}<span class="label text-xs">{b.followers} follower{b.followers===1?'':'s'}</span>{/if}</a></li>{:else}<li class="label col-span-full py-8 text-center"><Store class="mx-auto mb-2 size-6"/>{q?'No public business by that name or handle.':'No public profiles yet.'}</li>{/each}</ul>{/if}
 </section>
 {#if reels.length&&!q}<section aria-label="Reels"><h2 class="mb-3 font-semibold">Reels</h2><MartGrid items={reels} tall open={p=>open=p}/></section>{/if}
</div>
{#if open}<MartViewer post={open} close={()=>open=null}/>{/if}
