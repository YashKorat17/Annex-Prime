<script lang="ts">
 import type { ClassValue } from 'svelte/elements';
 import { soft } from '$lib/flight';
 import { initials } from '$lib/linkpage';
 // A product's small photo in its card. It fades in when it is here; with none, or one that does not load, the first letters of
 // the product's name stand in its place, never the browser's sign of a broken picture.
 let {src,title,words,class:css}:{src:string;title:string;words:string;class?:ClassValue}=$props();
 let lost=$state('');
</script>

{#if src&&lost!==src}<img {src} alt="" loading="lazy" decoding="async" draggable="false" onerror={()=>lost=src} class={['size-full',css]} {@attach soft}/>{:else}<span class={['font-semibold tracking-tight text-foreground/20',words]}>{initials(title)}</span>{/if}
