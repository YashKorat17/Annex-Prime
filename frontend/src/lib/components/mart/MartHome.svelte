<script lang="ts">
 import { Hash, Store } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import Avatar from '$lib/components/posts/Avatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import MartPostCard from './MartPostCard.svelte';
 import { martFeed, martHome, martLogo, martPath, signInLink, appLink } from '$lib/mart';
 import { askSignIn } from '$lib/martgate.svelte';
 import type { BusinessCard, Post, TagCount } from '$lib/posts.svelte';
 // AnnexMart's home, as Instagram's: the businesses in a row at the top, then the newest posts and reels of every public profile, one
 // after another, more as the page scrolls; beside it on a computer, signing up, businesses to follow and the hashtags people use.
 let businesses = $state<BusinessCard[]>([]); let tags = $state<TagCount[]>([]);
 let items = $state<Post[]>([]); let next = $state(''); let loaded = $state(false); let error = $state(''); let more = $state(false);
 $effect(() => { document.title = 'AnnexMart · Jewellery businesses, their posts and reels'; });
 $effect(() => {
  martHome().then(h => { businesses = h.businesses; tags = h.tags; }).catch(() => { /* the feed says what went wrong */ });
  martFeed().then(f => { items = f.items; next = f.next; }).catch(e => error = (e as Error).message).finally(() => loaded = true);
 });
 async function loadMore() { if (!next || more) return; more = true; try { const f = await martFeed({ before: next }); items = [...items, ...f.items]; next = f.next; } catch (e) { error = (e as Error).message; } finally { more = false; } }
 let end = $state<HTMLElement>();
 $effect(() => { const el = end; if (!el) return; const io = new IntersectionObserver(([e]) => { if (e.isIntersecting) void loadMore(); }, { rootMargin: '800px' }); io.observe(el); return () => io.disconnect(); });
</script>

<div class="mx-auto flex max-w-[64rem] justify-center gap-16 px-0 py-0 sm:px-4 sm:py-6 lg:py-8">
 <div class="w-full max-w-[29rem] min-w-0">
  <!-- The businesses, as the stories row. -->
  {#if businesses.length}<section aria-label="Businesses" class="mb-2 overflow-x-auto border-b px-2 py-3 sm:mb-4 sm:rounded-lg sm:border">
   <ul class="flex gap-3">{#each businesses as b (b.id)}<li><a href={martPath(`/${b.slug}`)} class="grid w-[4.5rem] justify-items-center gap-1 text-center"><Avatar name={b.name} src={martLogo(b.slug, b.logo)} size={64} ring="new"/><span class="w-full truncate text-xs" translate="no">{b.slug}</span></a></li>{/each}</ul>
  </section>{/if}

  {#if error && !items.length}<p class="text-destructive py-10 text-center">{error}</p>
  {:else if !loaded}{#each [0, 1] as i (i)}<div class="grid gap-3 py-4"><div class="flex items-center gap-3 px-3"><Skeleton class="size-9 rounded-full"/><Skeleton class="h-4 w-40"/></div><Skeleton class="aspect-square w-full rounded-none"/></div>{/each}
  {:else if !items.length}<div class="grid justify-items-center gap-3 py-20 text-center"><span class="grid size-16 place-items-center rounded-full border-2 border-foreground"><Store class="size-7"/></span><p class="text-xl font-semibold">No posts yet</p><p class="label max-w-xs">When jewellery businesses share their designs on AnnexOne, they show here.</p><Button href={martPath('/explore')} variant="outline">Explore businesses</Button></div>
  {:else}
   <div class="grid gap-2 sm:gap-6">{#each items as p (p.id)}<MartPostCard post={p}/>{/each}</div>
   <div bind:this={end} class="grid justify-items-center py-8">{#if more}<span class="label">Loading…</span>{:else if next}<Button variant="ghost" onclick={loadMore}>Show more</Button>{:else}<span class="label text-sm">You’re all caught up</span>{/if}</div>
  {/if}
 </div>

 <!-- Beside the feed, on a computer. -->
 <aside class="hidden w-80 shrink-0 lg:block">
  <div class="sticky top-8 grid gap-6">
   <section class="grid gap-3 rounded-xl border p-5">
    <p class="font-semibold">Sign up to follow businesses</p>
    <p class="label text-sm">See new designs from the jewellers you follow, like their posts and message them from your AnnexOne account.</p>
    <div class="flex gap-2"><Button class="flex-1" href={signInLink('/profile')}>Log in</Button><Button class="flex-1" variant="outline" href={signInLink('/profile', true)}>Sign up</Button></div>
   </section>
   {#if businesses.length}<section class="grid gap-3"><div class="flex items-center justify-between text-sm"><span class="text-muted-foreground font-semibold">Suggested for you</span><a href={martPath('/explore')} class="text-xs font-semibold hover:opacity-60">See all</a></div>
    <ul class="grid gap-3">{#each businesses.slice(0, 6) as b (b.id)}<li class="flex items-center gap-3"><a href={martPath(`/${b.slug}`)} class="shrink-0"><Avatar name={b.name} src={martLogo(b.slug, b.logo)} size={40}/></a><a href={martPath(`/${b.slug}`)} class="min-w-0 flex-1 leading-tight"><span class="flex items-center gap-1 truncate text-sm font-semibold" translate="no">{b.slug}{#if b.verified}<Verified/>{/if}</span><span class="label block truncate text-xs" translate="no">{b.name}{b.city ? ` · ${b.city}` : ''}</span></a><button type="button" class="text-xs font-semibold text-[#0095f6] hover:text-[#00376b]" onclick={() => askSignIn(`follow ${b.name}`, `/profile/${b.id}`)}>Follow</button></li>{/each}</ul>
   </section>{/if}
   {#if tags.length}<section class="grid gap-2"><span class="text-muted-foreground text-sm font-semibold">Trending</span><div class="flex flex-wrap gap-1.5">{#each tags.slice(0, 12) as t (t.tag)}<a href={martPath(`/tags/${encodeURIComponent(t.tag)}`)} class="hover:bg-muted inline-flex items-center gap-0.5 rounded-full border px-2.5 py-1 text-xs"><Hash class="size-3"/><span translate="no">{t.tag}</span></a>{/each}</div></section>{/if}
   <p class="label text-xs">© {new Date().getFullYear()} AnnexMart by <a href={appLink('/')} class="hover:underline">AnnexOne</a> · <a href={appLink('/privacy')} class="hover:underline">Privacy</a> · <a href={appLink('/terms')} class="hover:underline">Terms</a></p>
  </div>
 </aside>
</div>
