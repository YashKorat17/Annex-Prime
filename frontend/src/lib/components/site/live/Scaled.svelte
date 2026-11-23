<script lang="ts">
 import type { Snippet } from 'svelte';
 // A live screen is drawn at a fixed size, as the app looks on a counter PC (1200 × 750), and scaled to fit its place, so it
 // reads like a screenshot at any width. Its words stay English (translate="no"): it is a picture of the app.
 let { width = 1200, height = 750, children, class: cls = '' }: { width?: number; height?: number; children: Snippet; class?: string } = $props();
 let w = $state(0);
 let k = $derived(w ? w / width : 0);
</script>

<div bind:clientWidth={w} class={['relative', cls]} style:aspect-ratio={`${width} / ${height}`} translate="no" aria-hidden="true">
 <div class="absolute top-0 left-0 origin-top-left" style:width={`${width}px`} style:height={`${height}px`} style:transform={`scale(${k})`} style:visibility={k ? 'visible' : 'hidden'}>{@render children()}</div>
</div>
