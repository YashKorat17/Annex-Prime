<script lang="ts">
 import type { Snippet } from 'svelte';
 import { CheckCheck, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import type { FilePicks } from '$lib/filepicks.svelte';
 import type { StorageItem } from '$lib/storage';
 // What can be done with all that is ticked, at the foot of the screen: ticking the first one moves nothing on the page, and the folders
 // stay where they are to drag to. items is all the list shows; facts says more of what is ticked (its weight), children are the buttons.
 let {picks,items,facts,children}:{picks:FilePicks;items:StorageItem[];facts?:Snippet;children:Snippet}=$props();
 let all=$derived(items.length>0&&items.every(i=>picks.picked.has(i.id)));
</script>

{#if picks.on}<div class={['sticky bottom-[calc(var(--tabbar-h)+0.5rem)] z-20 mt-4 grid gap-2 rounded-2xl border border-black bg-white p-2.5 shadow-lg transition-opacity select-none lg:bottom-4',(picks.dragged.length>0||!!picks.over)&&'pointer-events-none opacity-0']} role="region" aria-label="What is selected">
 <div class="flex flex-wrap items-center gap-x-3 gap-y-1"><span class="font-medium tabular-nums">{picks.chosen.length} selected</span>{@render facts?.()}
  <Button size="sm" variant="ghost" class="ml-auto" disabled={!items.length} onclick={()=>picks.all(items,!all)}><CheckCheck data-icon="inline-start"/>{all?'Untick all':'Tick all'}</Button><Button size="icon-sm" variant="ghost" aria-label="Stop selecting" title="Stop selecting" onclick={()=>picks.stop()}><X/></Button></div>
 {#if picks.chosen.length}<div class="no-scrollbar -mx-1 flex gap-1.5 overflow-x-auto px-1 pb-0.5 *:shrink-0">{@render children()}</div>
 {:else}<p class="label">Tick what you want to work with, then choose here what to do with it.</p>{/if}
</div>{/if}
