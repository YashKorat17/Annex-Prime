<script lang="ts">
 import { ChevronLeft, ChevronRight, X, Heart } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import Avatar from '$lib/components/posts/Avatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import { ago, captionParts, type Post } from '$lib/posts.svelte';
 import { martMedia, martLogo } from '$lib/mart';
 // A public post or reel open: its photos one by one or its video, the business and its caption with hashtags.
 let {post,close}:{post:Post;close:()=>void}=$props();
 let at=$state(0);let m=$derived(post.media[at]);
</script>
<Dialog.Root open onOpenChange={o=>{if(!o)close()}}>
 <Dialog.Content class="max-h-[94dvh] gap-0 overflow-y-auto p-0 sm:max-w-4xl" showCloseButton={false}>
  <button type="button" class="absolute top-2 right-2 z-10 grid size-8 place-items-center rounded-full bg-white/90 text-black shadow" aria-label="Close" onclick={close}><X class="size-4"/></button>
  <Dialog.Title class="sr-only">{post.kind==='reel'?'Reel':'Post'} of {post.company}</Dialog.Title>
  <div class="grid md:grid-cols-[minmax(0,1.4fr)_minmax(16rem,1fr)]">
   <div class="relative grid place-items-center bg-black md:min-h-[30rem]">
    {#key `${post.id}/${at}`}{#if m?.video}<!-- svelte-ignore a11y_media_has_caption --><video src={martMedia(post,at)} poster={m.thumb?martMedia(post,at,true):undefined} class="max-h-[75dvh] w-full object-contain" controls autoplay playsinline loop></video>{:else if m}<img src={martMedia(post,at)} alt={post.caption||'Photo'} class="max-h-[75dvh] w-full object-contain"/>{/if}{/key}
    {#if post.media.length>1}{#if at>0}<button type="button" class="absolute left-2 grid size-9 place-items-center rounded-full bg-white/80" aria-label="Previous photo" onclick={()=>at--}><ChevronLeft class="size-5"/></button>{/if}{#if at<post.media.length-1}<button type="button" class="absolute right-2 grid size-9 place-items-center rounded-full bg-white/80" aria-label="Next photo" onclick={()=>at++}><ChevronRight class="size-5"/></button>{/if}{/if}
   </div>
   <div class="grid content-start gap-3 p-4">
    <a href={`/m/${post.slug}`} class="flex items-center gap-2 border-b pb-3" onclick={close}><Avatar name={post.company??''} src={martLogo(post.slug,post.logo)} size={36}/><span class="min-w-0"><span class="flex items-center gap-1 truncate font-semibold" translate="no">{post.company}{#if post.verified}<Verified/>{/if}</span><span class="label block">{post.kind==='reel'?'Reel':'Post'} · {ago(post.at)}</span></span></a>
    {#if post.caption}<p class="text-sm leading-relaxed break-words whitespace-pre-line" translate="no">{#each captionParts(post.caption) as part}{#if part.tag}<a class="font-medium text-blue-700 hover:underline" href={`/m/tags/${encodeURIComponent(part.tag)}`} onclick={close}>{part.text}</a>{:else}{part.text}{/if}{/each}</p>{/if}
    {#if post.likes}<p class="label flex items-center gap-1 text-sm"><Heart class="size-4"/>{post.likes} like{post.likes===1?'':'s'}</p>{/if}
    <p class="label text-xs"><a href="/login" class="underline">Sign in to AnnexOne</a> to like, follow and message this business.</p>
   </div>
  </div>
 </Dialog.Content>
</Dialog.Root>
