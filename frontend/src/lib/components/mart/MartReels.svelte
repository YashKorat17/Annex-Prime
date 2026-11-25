<script lang="ts">
 import { Clapperboard, Heart, MessageCircle, Send, Bookmark, Volume2, VolumeX } from '@lucide/svelte';
 import Avatar from '$lib/components/posts/Avatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import { captionParts, type Post } from '$lib/posts.svelte';
 import { martFeed, martLogo, martMedia, martPath } from '$lib/mart';
 import { askSignIn } from '$lib/martgate.svelte';
 // /reels: one reel at a time, the screen's height, scrolled one after another as on Instagram; the one in view plays.
 let items = $state<Post[]>([]); let next = $state(''); let loaded = $state(false); let error = $state(''); let muted = $state(true); let more = $state(false);
 $effect(() => { document.title = 'Reels · AnnexMart'; });
 $effect(() => { martFeed({ kind: 'reel' }).then(f => { items = f.items; next = f.next; }).catch(e => error = (e as Error).message).finally(() => loaded = true); });
 async function loadMore() { if (!next || more) return; more = true; try { const f = await martFeed({ kind: 'reel', before: next }); items = [...items, ...f.items]; next = f.next; } catch { /* the next scroll tries again */ } finally { more = false; } }
 // Plays the reel most in view and pauses the rest; nearing the last one loads more.
 function watch(v: HTMLVideoElement, last: boolean) {
  const io = new IntersectionObserver(([e]) => { if (e.isIntersecting) { void v.play().catch(() => { /* waits for a tap */ }); if (last) void loadMore(); } else v.pause(); }, { threshold: 0.65 });
  io.observe(v); return { destroy: () => io.disconnect() };
 }
</script>
<div class="h-[calc(100dvh-7rem)] snap-y snap-mandatory overflow-y-auto md:h-dvh">
 {#if error}<p class="text-destructive py-20 text-center">{error}</p>
 {:else if !loaded}<p class="label py-20 text-center">Loading reels…</p>
 {:else if !items.length}<div class="grid h-full place-items-center text-center"><div class="grid justify-items-center gap-2"><Clapperboard class="size-10"/><p class="text-lg font-semibold">No reels yet</p></div></div>
 {:else}
  {#each items as r, i (r.id)}
   <section class="flex h-full snap-start snap-always items-center justify-center py-0 md:py-4" aria-label={`Reel by ${r.company}`}>
    <div class="relative flex h-full items-end gap-3">
     <div class="relative h-full overflow-hidden bg-black md:rounded-lg" style="aspect-ratio: 9 / 16; max-width: 100vw">
      <!-- svelte-ignore a11y_media_has_caption -->
      <video use:watch={i === items.length - 1} src={martMedia(r)} poster={r.media[0]?.thumb ? martMedia(r, 0, true) : undefined} class="size-full object-cover" {muted} loop playsinline preload="metadata" ondblclick={() => askSignIn('like this reel', `/profile/${r.tid}`)} onclick={() => muted = !muted}></video>
      <button type="button" class="absolute top-3 right-3 grid size-8 place-items-center rounded-full bg-black/50 text-white" aria-label={muted ? 'Sound on' : 'Sound off'} onclick={() => muted = !muted}>{#if muted}<VolumeX class="size-4"/>{:else}<Volume2 class="size-4"/>{/if}</button>
      <div class="pointer-events-none absolute inset-x-0 bottom-0 grid gap-2 bg-gradient-to-t from-black/75 to-transparent p-4 pr-16 text-white md:pr-4">
       <div class="pointer-events-auto flex items-center gap-2"><a href={martPath(`/${r.slug}`)} class="flex min-w-0 items-center gap-2"><Avatar name={r.company ?? ''} src={martLogo(r.slug, r.logo)} size={32}/><span class="truncate text-sm font-semibold" translate="no">{r.slug}</span>{#if r.verified}<Verified/>{/if}</a><button type="button" class="rounded-md border border-white/70 px-2.5 py-0.5 text-xs font-semibold" onclick={() => askSignIn(`follow ${r.company}`, `/profile/${r.tid}`)}>Follow</button></div>
       {#if r.caption}<p class="pointer-events-auto line-clamp-2 text-sm" translate="no">{#each captionParts(r.caption) as part}{#if part.tag}<a class="font-semibold" href={martPath(`/tags/${encodeURIComponent(part.tag)}`)}>{part.text}</a>{:else}{part.text}{/if}{/each}</p>{/if}
      </div>
      <!-- On a phone the buttons sit over the reel; on a computer beside it. -->
      <div class="absolute right-2 bottom-20 grid gap-4 text-white md:hidden">{@render actions(r)}</div>
     </div>
     <div class="hidden gap-5 pb-4 md:grid">{@render actions(r)}</div>
    </div>
   </section>
  {/each}
 {/if}
</div>
{#snippet actions(r: Post)}
 <button type="button" class="grid justify-items-center gap-0.5 text-xs font-medium" aria-label="Like" onclick={() => askSignIn('like this reel', `/profile/${r.tid}`)}><Heart class="size-7"/>{r.likes ? r.likes.toLocaleString('en-IN') : ''}</button>
 <button type="button" class="grid justify-items-center" aria-label="Comment" onclick={() => askSignIn('comment', `/profile/${r.tid}`)}><MessageCircle class="size-7 -scale-x-100"/></button>
 <button type="button" class="grid justify-items-center" aria-label="Share" onclick={() => askSignIn('share this reel', `/profile/${r.tid}`)}><Send class="size-7"/></button>
 <button type="button" class="grid justify-items-center" aria-label="Save" onclick={() => askSignIn('save this reel', `/profile/${r.tid}`)}><Bookmark class="size-7"/></button>
{/snippet}
