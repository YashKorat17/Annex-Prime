<script lang="ts">
 import { Bookmark, ChevronLeft, ChevronRight, Heart, MessageCircle, Send, Volume2, VolumeX } from '@lucide/svelte';
 import Avatar from '$lib/components/posts/Avatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import { ago, captionParts, type Post } from '$lib/posts.svelte';
 import { martLogo, martMedia, martPath } from '$lib/mart';
 import { askSignIn } from '$lib/martgate.svelte';
 // One post or reel in the feed, as on Instagram: the business, its photos one by one (or the reel, playing muted while in view),
 // Like, Comment, Share and Save (each asks a visitor to sign in), the likes and the caption with its hashtags.
 let { post }: { post: Post } = $props();
 let at = $state(0);
 let m = $derived(post.media[at]);
 let more = $state(false);
 let muted = $state(true);
 let video = $state<HTMLVideoElement>();
 const next = $derived(`/profile/${post.tid}`);
 // A reel plays while most of it is on the screen, and stops once scrolled past.
 $effect(() => {
  const v = video; if (!v) return;
  const seen = new IntersectionObserver(([e]) => { if (e.isIntersecting) void v.play().catch(() => { /* the browser waits for a tap */ }); else v.pause(); }, { threshold: 0.6 });
  seen.observe(v); return () => seen.disconnect();
 });
 let long = $derived((post.caption ?? '').length > 140);
</script>
<article class="grid border-b pb-4 sm:rounded-lg sm:border sm:pb-0" aria-label={`${post.kind === 'reel' ? 'Reel' : 'Post'} by ${post.company}`}>
 <header class="flex items-center gap-3 px-3 py-2.5">
  <a href={martPath(`/${post.slug}`)} class="shrink-0"><Avatar name={post.company ?? ''} src={martLogo(post.slug, post.logo)} size={36} ring="new"/></a>
  <div class="min-w-0 flex-1 leading-tight">
   <div class="flex items-center gap-1 text-sm"><a href={martPath(`/${post.slug}`)} class="truncate font-semibold hover:opacity-70" translate="no">{post.company}</a>{#if post.verified}<Verified/>{/if}<span class="text-muted-foreground">·</span><a href={martPath(`/p/${post.id}`)} class="text-muted-foreground shrink-0 hover:underline"><time datetime={post.at}>{ago(post.at)}</time></a></div>
   {#if post.city}<div class="label truncate text-xs" translate="no">{post.city}</div>{/if}
  </div>
  <button type="button" class="rounded-lg px-3 py-1.5 text-sm font-semibold text-[#0095f6] hover:text-[#00376b]" onclick={() => askSignIn(`follow ${post.company}`, next)}>Follow</button>
 </header>

 <div class="relative bg-black sm:mx-0">
  {#key `${post.id}/${at}`}
   {#if m?.video}<!-- svelte-ignore a11y_media_has_caption --><video bind:this={video} src={martMedia(post, at)} poster={m.thumb ? martMedia(post, at, true) : undefined} class="aspect-[4/5] w-full object-cover" {muted} playsinline loop preload="metadata" ondblclick={() => askSignIn('like this reel', next)}></video>
    <button type="button" class="absolute right-3 bottom-3 grid size-8 place-items-center rounded-full bg-black/60 text-white" aria-label={muted ? 'Sound on' : 'Sound off'} onclick={() => muted = !muted}>{#if muted}<VolumeX class="size-4"/>{:else}<Volume2 class="size-4"/>{/if}</button>
   {:else if m}<button type="button" class="block w-full" ondblclick={() => askSignIn('like this post', next)} aria-label="Double-tap to like"><img src={martMedia(post, at)} alt={post.caption?.slice(0, 120) || `Photo by ${post.company}`} loading="lazy" class="aspect-square w-full bg-muted object-cover"/></button>{/if}
  {/key}
  {#if post.media.length > 1}
   {#if at > 0}<button type="button" class="absolute top-1/2 left-2 grid size-7 -translate-y-1/2 place-items-center rounded-full bg-white/85 text-black shadow" aria-label="Previous photo" onclick={() => at--}><ChevronLeft class="size-4"/></button>{/if}
   {#if at < post.media.length - 1}<button type="button" class="absolute top-1/2 right-2 grid size-7 -translate-y-1/2 place-items-center rounded-full bg-white/85 text-black shadow" aria-label="Next photo" onclick={() => at++}><ChevronRight class="size-4"/></button>{/if}
   <span class="absolute top-3 right-3 rounded-full bg-black/60 px-2 py-0.5 text-xs font-medium text-white tabular-nums">{at + 1}/{post.media.length}</span>
  {/if}
 </div>
 {#if post.media.length > 1}<div class="flex justify-center gap-1 pt-2.5" aria-hidden="true">{#each post.media as _, i (i)}<span class={['size-1.5 rounded-full', i === at ? 'bg-[#0095f6]' : 'bg-muted-foreground/30']}></span>{/each}</div>{/if}

 <div class="grid gap-1.5 px-3 pt-2 pb-3">
  <div class="-ml-2 flex items-center">
   <button type="button" class="grid size-10 place-items-center rounded-full hover:opacity-60" aria-label="Like" onclick={() => askSignIn('like this post', next)}><Heart class="size-6"/></button>
   <button type="button" class="grid size-10 place-items-center rounded-full hover:opacity-60" aria-label="Comment" onclick={() => askSignIn('comment', next)}><MessageCircle class="size-6 -scale-x-100"/></button>
   <button type="button" class="grid size-10 place-items-center rounded-full hover:opacity-60" aria-label="Share" onclick={() => askSignIn('share this post', next)}><Send class="size-6"/></button>
   <button type="button" class="ml-auto grid size-10 place-items-center rounded-full hover:opacity-60" aria-label="Save" onclick={() => askSignIn('save this post', next)}><Bookmark class="size-6"/></button>
  </div>
  {#if post.likes}<p class="text-sm font-semibold tabular-nums">{post.likes.toLocaleString('en-IN')} like{post.likes === 1 ? '' : 's'}</p>{/if}
  {#if post.caption}<p class={['text-sm leading-snug break-words whitespace-pre-line', long && !more && 'line-clamp-2']} translate="no"><a href={martPath(`/${post.slug}`)} class="mr-1.5 font-semibold">{post.slug}</a>{#each captionParts(post.caption) as part}{#if part.tag}<a class="text-[#00376b] hover:underline" href={martPath(`/tags/${encodeURIComponent(part.tag)}`)}>{part.text}</a>{:else}{part.text}{/if}{/each}</p>
   {#if long && !more}<button type="button" class="label justify-self-start text-sm" onclick={() => more = true}>more</button>{/if}{/if}
  <a href={martPath(`/p/${post.id}`)} class="label justify-self-start text-sm hover:underline">View {post.kind === 'reel' ? 'reel' : 'post'}</a>
 </div>
</article>
