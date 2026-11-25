<script lang="ts">
 import { logoSrc, initials } from '$lib/posts.svelte';
 // A business's round picture (its logo, else its initials). ring: none, a live story not yet seen (coloured) or seen (grey).
 // src: the picture's own address (public AnnexMart pages, signed out), in place of the logo's.
 let {name,logo='',size=56,ring='none',src=''}:{name:string;logo?:string;size?:number;ring?:'none'|'new'|'seen';src?:string}=$props();
 let broken=$state(false);
</script>
<span class={['story-ring inline-grid shrink-0 place-items-center rounded-full',ring==='new'&&'story-ring-new',ring==='seen'&&'story-ring-seen']} style:width={`${size}px`} style:height={`${size}px`}>
 <span class="grid size-full place-items-center overflow-hidden rounded-full border-2 border-background bg-muted text-muted-foreground" style:font-size={`${Math.max(10,size/3)}px`}>
  {#if (src||logo)&&!broken}<img src={src||logoSrc(logo)} alt="" class="size-full object-cover" loading="lazy" onerror={()=>broken=true}/>{:else}<span class="font-semibold">{initials(name)}</span>{/if}
 </span>
</span>
<style>
 .story-ring{padding:2px}
 .story-ring-new{background:conic-gradient(from 210deg,#f58529,#dd2a7b,#8134af,#515bd4,#f58529)}
 .story-ring-seen{background:var(--color-border,#d4d4d8)}
</style>
