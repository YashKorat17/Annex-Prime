<script lang="ts">
 import { ImagePlus, X } from '@lucide/svelte';
 import { Input } from '$lib/components/ui/input';
 import { imageSrc, today } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The day samples were given, a note and photos of them or of the place's slip: the same for samples of an invoice (TouchGive) and for
 // a piece on none (TouchAdd).
 let {given=$bindable(today()),note=$bindable(''),photos=$bindable([]),uploading=$bindable(false),error=$bindable(''),store}:{given?:string;note?:string;photos?:string[];uploading?:boolean;error?:string;store?:WorkspaceStore}=$props();
 async function addPhotos(e:Event){const input=e.currentTarget as HTMLInputElement,files=[...input.files??[]].slice(0,8-photos.length);if(!files.length||!store)return;uploading=true;error='';
  try{for(const f of files)photos=[...photos,await store.addImage(f,'touch')]}catch(err){error=(err as Error).message}finally{uploading=false;input.value=''}}
</script>

<section class="grid gap-2.5" aria-label="Date, photos and note">
 <div class="grid gap-3 sm:grid-cols-[11rem_minmax(0,1fr)]"><label class="field"><span class="label">Given on</span><Input type="date" max={today()} bind:value={given}/></label><label class="field"><span class="label">Note (optional)</span><Input maxlength={300} placeholder="e.g. slip number" bind:value={note}/></label></div>
 <div class="flex flex-wrap items-center gap-2">
  {#each photos as id (id)}<div class="relative size-16 overflow-hidden rounded-md border"><img src={imageSrc(id,true)} alt="" class="size-full object-cover"/><button type="button" class="absolute top-0.5 right-0.5 grid size-5 place-items-center rounded-full bg-black/70 text-white" aria-label="Remove this photo" onclick={()=>photos=photos.filter(x=>x!==id)}><X class="size-3"/></button></div>{/each}
  {#if photos.length<8&&store}<label class={['press grid size-16 cursor-pointer place-items-center rounded-md border border-dashed text-muted-foreground hover:bg-muted',uploading&&'pointer-events-none opacity-60']} title="Photos of the samples or of the slip"><ImagePlus class="size-5"/><span class="sr-only">Add photos</span><input class="sr-only" type="file" accept="image/jpeg,image/png,image/webp" multiple onchange={addPhotos}/></label>{/if}
  <span class="label">{#if uploading}Adding the photos…{:else}Photos of the samples or the slip{/if}</span>
 </div>
</section>
