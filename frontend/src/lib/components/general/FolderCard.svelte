<script lang="ts">
 import { Folder, FolderInput } from '@lucide/svelte';
 import type { HTMLAttributes } from 'svelte/elements';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import FileMarks from './FileMarks.svelte';
 import ItemMenu from './ItemMenu.svelte';
 import type { FilePicks } from '$lib/filepicks.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import type { StorageItem } from '$lib/storage';
 // A folder among the tiles of Storage and the CAD Designer. While something it can take is held over it, it turns black: letting go puts
 // it there. free: it could take what is being dragged, so it stands out from the folders that could not. The page says what is dragged on
 // it and dropped on it, by the attributes it passes on.
 let {folder,picks,choices,free=true,...rest}:{folder:StorageItem;picks:FilePicks;choices:()=>MenuList;free?:boolean}&HTMLAttributes<HTMLDivElement>=$props();
 let on=$derived(picks.picked.has(folder.id)),hot=$derived(picks.over?.id===folder.id),carried=$derived(picks.dragged.some(i=>i.id===folder.id));
 // While something is dragged the folder shows its icon, as nothing is ticked then.
 let boxed=$derived(picks.on&&!picks.dragged.length&&!hot);
</script>

<div role="group" aria-label={folder.name} {...rest} class={['group/tile relative flex min-w-0 items-center rounded-2xl border pr-1 transition-colors',hot?'border-black bg-black text-white':'hover:bg-muted/60 bg-white',on&&!hot&&'border-foreground ring-1 ring-foreground',picks.dragged.length>0&&!hot&&(carried||!free?'opacity-40':'border-foreground border-dashed')]}>
 <button type="button" class="flex min-h-12 min-w-0 flex-1 items-center gap-2.5 rounded-lg py-1.5 pl-3 text-left" title={folder.name} onclick={e=>picks.tap(e,folder)}><span class={[boxed?'invisible':!hot&&!picks.dragged.length&&'pointer-fine:group-hover/tile:invisible']}>{#if hot}<FolderInput class="size-5 shrink-0"/>{:else}<Folder class="size-5 shrink-0"/>{/if}</span><span class="min-w-0"><span class="block truncate font-medium" translate="no">{folder.name}</span>{#if !hot}<span class="mt-0.5 flex flex-wrap gap-1 empty:hidden"><FileMarks item={folder}/></span>{/if}</span></button>
 <!-- The box to tick it lies over the folder's icon and takes its place, so nothing moves under the hand. -->
 <label class={['absolute inset-y-0 left-0 w-11 cursor-pointer place-items-center',boxed?'grid':['hidden',!hot&&!picks.dragged.length&&'pointer-fine:group-hover/tile:grid']]}><Checkbox checked={on} onCheckedChange={()=>picks.pick(folder)} aria-label={`Select ${folder.name}`}/></label>
 <ItemMenu name={folder.name} {choices}/>
</div>
