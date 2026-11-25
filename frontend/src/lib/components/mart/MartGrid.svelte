<script lang="ts">
 import { Play, Layers, Heart } from '@lucide/svelte';
 import { martMedia } from '$lib/mart';
 import type { Post } from '$lib/posts.svelte';
 // Posts and reels as tiles; a tap opens one.
 let {items,open,tall=false}:{items:Post[];open:(p:Post)=>void;tall?:boolean}=$props();
</script>
<ul class={['grid gap-1',tall?'grid-cols-3 sm:grid-cols-4':'grid-cols-3']}>
 {#each items as p (p.id)}<li><button type="button" class={['group relative block w-full overflow-hidden bg-muted',tall?'aspect-[9/16]':'aspect-square']} onclick={()=>open(p)} aria-label={p.caption||`${p.kind==='reel'?'Reel':'Post'} of ${p.company}`}>
  {#if p.media[0]?.video&&!p.media[0].thumb}<video src={`${martMedia(p)}#t=0.5`} class="size-full object-cover" muted playsinline preload="metadata"></video>{:else}<img src={martMedia(p,0,true)} alt={p.caption?.slice(0,80)||''} loading="lazy" class="size-full object-cover transition group-hover:scale-[1.02]"/>{/if}
  <span class="absolute top-1.5 right-1.5 text-white drop-shadow">{#if p.kind==='reel'}<Play class="size-5 fill-white"/>{:else if p.media.length>1}<Layers class="size-5"/>{/if}</span>
  {#if p.likes}<span class="absolute bottom-1.5 left-1.5 flex items-center gap-0.5 text-xs font-medium text-white drop-shadow"><Heart class="size-3 fill-white"/>{p.likes}</span>{/if}
 </button></li>{/each}
</ul>
