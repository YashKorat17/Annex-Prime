<script lang="ts">
 import type { Snippet } from 'svelte';
 import { Star, X } from '@lucide/svelte';
 // The pictures of a CAD design or a die, in their order. The first is the main one: every tile, list, brochure and die shows that one,
 // so choosing another as main moves it to the front. onmain and onremove are given only where the person may change them, onopen shows a
 // picture full size. What stands after the pictures (adding one, one being drawn) is the children.
 let {pictures,busy=false,onmain,onremove,onopen,children}:{pictures:{key:string;src:string}[];busy?:boolean;onmain?:(i:number)=>void;onremove?:(i:number)=>void;onopen?:(i:number)=>void;children?:Snippet}=$props();
 const corner='absolute grid size-6 place-items-center rounded-full pointer-coarse:size-7';
</script>

<div class="flex flex-wrap gap-2">{#each pictures as p,i (p.key)}<div class={['relative size-24 overflow-hidden rounded-md border',!i&&pictures.length>1&&'border-foreground ring-1 ring-foreground']}>
 {#if onopen}<button type="button" class="block size-full cursor-zoom-in" aria-label={`Picture ${i+1} full size`} onclick={()=>onopen(i)}><img src={p.src} alt="" loading="lazy" decoding="async" class="size-full object-cover"/></button>
 {:else}<img src={p.src} alt="" loading="lazy" decoding="async" class="size-full object-cover"/>{/if}
 {#if !i&&pictures.length>1}<span class="pointer-events-none absolute bottom-1 left-1 flex items-center gap-1 rounded bg-black/75 px-1.5 py-0.5 text-[11px] font-medium text-white"><Star class="size-3 fill-current"/>Main</span>
 {:else if i&&onmain}<button type="button" class={[corner,'bottom-1 left-1 bg-white/90 text-black shadow-sm']} disabled={busy} aria-label={`Make picture ${i+1} the main one`} title="Make it the main picture" onclick={()=>onmain(i)}><Star class="size-3.5"/></button>{/if}
 {#if onremove}<button type="button" class={[corner,'top-1 right-1 bg-black/70 text-white']} disabled={busy} aria-label={`Remove picture ${i+1}`} title="Remove this picture" onclick={()=>onremove(i)}><X class="size-3.5"/></button>{/if}
</div>{/each}{@render children?.()}</div>
