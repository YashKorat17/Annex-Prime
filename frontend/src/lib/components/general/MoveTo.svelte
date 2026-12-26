<script lang="ts">
 import { FolderInput } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import FolderPicker from './FolderPicker.svelte';
 import type { StorageItem } from '$lib/storage';
 // Puts files and folders into another folder of the CAD Designer (cad) or of Storage: what dragging them onto it does, for a phone and
 // for a folder that is not on the page. home is the CAD Designer's own folder, blank for who may not add to it, and always blank in
 // Storage, where it is the place in no folder. The page moves them (onmove).
 let {items,cad=true,home='',homeClosed=false,onclose,onmove}:{items:StorageItem[];cad?:boolean;home?:string;homeClosed?:boolean;onclose:()=>void;onmove:(folder:string,name:string)=>void}=$props();
 let folder=$state('');let name=$state('');
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title class="break-words">{#if items.length===1}Move <span translate="no">{items[0].name}</span>{:else}Move {items.length} items{/if}</Dialog.Title><Dialog.Description>Whoever has the folder you choose sees them there.</Dialog.Description></Dialog.Header>
 <FolderPicker {cad} {home} {homeClosed} without={items.map(i=>i.id)} bind:value={folder} bind:name/>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={onclose}>Cancel</Button><Button disabled={cad&&!folder} onclick={()=>onmove(folder,name)}><FolderInput data-icon="inline-start"/>Move</Button></div>
</Dialog.Content></Dialog.Root>
