<script lang="ts">
 import { untrack } from 'svelte';
 import { BookImage, Check, Plus, RotateCcw, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { BrochureItem } from '$lib/brochure';
 import type { BrochureEdit } from '$lib/brochurepicks';
 import { imageSrc } from '$lib/types';
 // One item of the PDF Maker's brochure, changed for the brochure alone: its name, its text, each detail (blank leaves it out), lines of
 // its own, and which of its photos show, in the order they are ticked. The product or design itself stays as it is.
 // item is what the brochure would say without these changes; images are the record's photos.
 let {item,images,edit,most,onsave,onclose}:{item:BrochureItem;images:string[];edit?:BrochureEdit;most:number;onsave:(edit:BrochureEdit|undefined)=>void;onclose:()=>void}=$props();
 let title=$state(untrack(()=>edit?.title??item.title));let notes=$state(untrack(()=>edit?.notes??item.notes));
 let facts=$state(untrack(()=>item.facts.map(([label,value])=>({label,value:edit?.facts?.[label]??value,was:value}))));
 let more=$state(untrack(()=>(edit?.more??[]).map(([label,value])=>({label,value}))));
 let photos=$state<string[]>(untrack(()=>{const kept=(edit?.photos??images).filter(i=>images.includes(i));return kept.slice(0,5)}));
 function tick(i:string){photos=photos.includes(i)?photos.filter(x=>x!==i):photos.length<5?[...photos,i]:photos}
 // Only what differs is kept, so a later change of the product still shows in the brochure.
 function save(){
  const out:BrochureEdit={};
  if(title.trim()&&title.trim()!==item.title)out.title=title.trim();
  if(notes.trim()!==item.notes.trim())out.notes=notes.trim();
  // A detail changed before but not shown now (its box is off) keeps its change.
  const changed:Record<string,string>={...edit?.facts};
  for(const f of facts){if(f.value.trim()===f.was)delete changed[f.label];else changed[f.label]=f.value.trim()}
  if(Object.keys(changed).length)out.facts=changed;
  const lines=more.filter(m=>m.value.trim()).map((m):[string,string]=>[m.label.trim(),m.value.trim()]);
  if(lines.length)out.more=lines;
  if(images.length&&photos.join()!==images.slice(0,5).join())out.photos=[...photos];
  onsave(Object.keys(out).length?out:undefined);
 }
</script>
<Dialog.Root open onOpenChange={v=>{if(!v)onclose()}}><Dialog.Content class="flex max-h-[92vh] flex-col gap-4 sm:max-w-lg">
 <Dialog.Header><Dialog.Title class="truncate pr-8" translate="no">{item.title}</Dialog.Title><Dialog.Description>Changes here are for this brochure alone. The product or design stays as it is.</Dialog.Description></Dialog.Header>
 <div class="-mx-1 grid min-h-0 gap-4 overflow-y-auto px-1">
  <fieldset class="grid gap-2"><legend class="label mb-2">Photos that show{#if images.length>1} · tick them in the order you want{/if}</legend>
   {#if images.length}<div class="grid grid-cols-4 gap-2 sm:grid-cols-5">{#each images as i (i)}{const at=$derived(photos.indexOf(i))}<button type="button" aria-pressed={at>=0} aria-label={at>=0?`Photo ${at+1}, leave it out`:'Show this photo'} onclick={()=>tick(i)} class={['relative aspect-square cursor-pointer overflow-hidden rounded-md border-2 bg-white transition-opacity',at>=0?'border-foreground':'border-transparent opacity-45 hover:opacity-80']}>
     <img src={imageSrc(i,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/>
     {#if at>=0}<span class="bg-foreground text-background absolute top-1 left-1 grid h-5 min-w-5 place-items-center rounded-full px-1 text-[11px] font-semibold tabular-nums">{at?at+1:'Main'}</span>{/if}</button>{/each}</div>
    <p class="label text-xs">{#if !photos.length}No photo shows: the initials stand in its place.{:else if photos.length>most}This layout shows {most===1?'the main photo only':`the first ${most}`}. Choose more photos under How it looks.{:else}Up to 5 photos an item.{/if}</p>
   {:else}<p class="label flex items-center gap-2 rounded-md border border-dashed px-3 py-4 text-sm"><BookImage class="size-4"/>It has no photos of its own.</p>{/if}
  </fieldset>
  <label class="field"><span class="label">Name</span><Input bind:value={title} maxlength={120}/></label>
  {#if facts.length}<fieldset class="grid gap-2"><legend class="label mb-2">Details · empty one to leave it out</legend>
   {#each facts as f (f.label)}<div class="grid grid-cols-[7rem_minmax(0,1fr)_auto] items-center gap-2"><span class="label truncate text-sm">{f.label}</span>{#if f.value.includes('\n')||f.was.includes('\n')}<Textarea rows={3} aria-label={f.label} bind:value={f.value}/>{:else}<Input aria-label={f.label} bind:value={f.value} maxlength={200}/>{/if}<Button variant="ghost" size="icon-sm" disabled={f.value===f.was} aria-label={`${f.label} as it was`} title="As it was" onclick={()=>f.value=f.was}><RotateCcw/></Button></div>{/each}
  </fieldset>{/if}
  <fieldset class="grid gap-2"><legend class="label mb-2">Your own lines</legend>
   {#each more as m,i (i)}<div class="grid grid-cols-[7rem_minmax(0,1fr)_auto] items-center gap-2"><Input aria-label="Label" placeholder="Offer" bind:value={m.label} maxlength={24}/><Input aria-label="Text" placeholder="No making charge this month" bind:value={m.value} maxlength={200}/><Button variant="ghost" size="icon-sm" aria-label="Take this line out" onclick={()=>more=more.filter((_,k)=>k!==i)}><X/></Button></div>{/each}
   {#if more.length<5}<Button class="justify-self-start" size="sm" variant="outline" onclick={()=>more=[...more,{label:'',value:''}]}><Plus data-icon="inline-start"/>Add a line</Button>{/if}
  </fieldset>
  <label class="field"><span class="label">Text under the details</span><Textarea rows={3} bind:value={notes} maxlength={600}/></label>
 </div>
 <div class="flex flex-wrap justify-end gap-2 border-t pt-3">{#if edit}<Button variant="ghost" class="mr-auto" onclick={()=>onsave(undefined)}><RotateCcw data-icon="inline-start"/>Undo all changes</Button>{/if}<Button variant="outline" onclick={onclose}>Cancel</Button><Button onclick={save}><Check data-icon="inline-start"/>Save</Button></div>
</Dialog.Content></Dialog.Root>
