<script lang="ts">
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import type { Counted } from '$lib/storage';
 // The CAD Designer's categories in one row above the designs, to look at one of them with a single press. The row moves sideways where
 // it is longer than the page. A company with more of them than are found that way gets the searchable box instead (CadDesigner.svelte).
 let {categories,value=$bindable('')}:{categories:Counted[];value?:string}=$props();
 const chip='press h-8 rounded-full border px-3.5 data-[state=on]:border-black data-[state=on]:bg-black data-[state=on]:text-white data-[state=on]:hover:bg-black data-[state=on]:hover:text-white pointer-coarse:h-9';
 // Stands for all of them; a category's own name never has a space around it, so none is mistaken for it.
 const every=' ';
</script>

<ToggleGroup.Root type="single" spacing={1.5} class="no-scrollbar min-w-0 flex-nowrap overflow-x-auto max-sm:-mx-3 max-sm:max-w-none max-sm:px-3" aria-label="Category" bind:value={()=>value||every,v=>value=v===every?'':v}>
 <ToggleGroup.Item value={every} class={chip}>All</ToggleGroup.Item>
 {#each categories as c (c.name)}<ToggleGroup.Item value={c.name} class={chip}><span translate="no">{c.name}</span><span class="tabular-nums opacity-60">{c.count}</span></ToggleGroup.Item>{/each}
</ToggleGroup.Root>
