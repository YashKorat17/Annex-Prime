<script lang="ts">
 import { ArrowDownWideNarrow, LayoutGrid, List } from '@lucide/svelte';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { buttonVariants } from '$lib/components/ui/button';
 import type { FileView, Layout } from '$lib/fileview.svelte';
 // The order the files of a page stand in, and whether they are tiles or a list. On a phone both are in the one menu, as there is no
 // room for a second control beside the search. fixed says the order when the page itself decides it (the last downloaded first).
 let {view,sorts,fixed=''}:{view:FileView;sorts:readonly (readonly [string,string])[];fixed?:string}=$props();
 const layouts=[['tiles','Tiles',LayoutGrid],['list','List',List]] as const;
 let now=$derived(fixed||(sorts.find(([k])=>k===view.sort)?.[1]??''));
</script>

<DropdownMenu.Root>
 <DropdownMenu.Trigger class={buttonVariants({variant:'outline',class:'max-sm:size-10 max-sm:px-0'})} aria-label={`Order: ${now}`} title={now}><ArrowDownWideNarrow/><span class="max-sm:hidden">{now}</span></DropdownMenu.Trigger>
 <DropdownMenu.Content align="end">
  {#if !fixed}<DropdownMenu.RadioGroup aria-label="Order" value={view.sort} onValueChange={sort=>view.set({sort})}>{#each sorts as [key,label] (key)}<DropdownMenu.RadioItem value={key}>{label}</DropdownMenu.RadioItem>{/each}</DropdownMenu.RadioGroup>
  {:else}<p class="label px-2.5 py-1.5">{fixed}</p>{/if}
  <div class="sm:hidden"><DropdownMenu.Separator/><DropdownMenu.RadioGroup aria-label="Show as" value={view.layout} onValueChange={v=>view.set({layout:v as Layout})}>{#each layouts as [key,label,Icon] (key)}<DropdownMenu.RadioItem value={key}><Icon/>{label}</DropdownMenu.RadioItem>{/each}</DropdownMenu.RadioGroup></div>
 </DropdownMenu.Content>
</DropdownMenu.Root>
<ToggleGroup.Root type="single" variant="outline" class="max-sm:hidden" aria-label="Show as" bind:value={()=>view.layout,v=>{if(v)view.set({layout:v as Layout})}}>{#each layouts as [key,label,Icon] (key)}<ToggleGroup.Item value={key} aria-label={label} title={label}><Icon/></ToggleGroup.Item>{/each}</ToggleGroup.Root>
