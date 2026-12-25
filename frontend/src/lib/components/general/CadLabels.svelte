<script lang="ts">
 import { Download, Printer } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Switch } from '$lib/components/ui/switch';
 import { cadLabelLines, cadLabelSize, cadLabelSizes, cadLabelStart, cadLabelText, type CadLabelLook } from '$lib/cadlabels';
 import { codeDefaults, qrUrl } from '$lib/codes';
 import { printInBrowser } from '$lib/printroute';
 import { designCode, type StorageItem } from '$lib/storage';
 // QR codes of designs to stick on their dies (lib/cadlabelpdf.ts draws them). The code holds the design's own ID: scanned in the CAD
 // Designer or on the Scanner page, it opens that design. How they print stays on this device.
 let {items,onclose}:{items:StorageItem[];onclose:()=>void}=$props();
 const key='annex:cadlabels';
 function saved():Partial<CadLabelLook>{try{return JSON.parse(localStorage.getItem(key)??'')??{}}catch{return {}}}
 let look=$state<CadLabelLook>({...cadLabelStart,...saved(),copies:1});let busy=$state(false);
 $effect(()=>{const v=JSON.stringify(look);try{localStorage.setItem(key,v)}catch{/* no storage */}});
 let size=$derived(cadLabelSize(look.size));let tall=$derived(size.h>size.w);let first=$derived(items[0]);
 let copies=$derived(Math.min(50,Math.max(1,Math.round(Number(look.copies))||1)));
 async function make(print:boolean){busy=true;
  try{const {buildCadLabels}=await import('$lib/cadlabelpdf');const {document:doc,filename}=await buildCadLabels(items,{...look,copies});if(print)printInBrowser(doc,filename);else doc.save(filename)}
  catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>{items.length===1?'QR code of the design':`QR codes of ${items.length} designs`}</Dialog.Title><Dialog.Description>Stick one on the die. Scanning it in the CAD Designer or on the Scanner page opens the design.</Dialog.Description></Dialog.Header>
 <div class="grid gap-4">
  <!-- The first sticker, about as it prints -->
  {#if first}<div class="bg-muted/50 grid place-items-center rounded-md border py-6"><div class={['bg-white text-black shadow-sm ring-1 ring-black/10',tall?'grid justify-items-center p-1.5':'flex items-center gap-2 p-1.5']} style:width={tall?'8.5rem':'15rem'}>
   <img src={qrUrl(cadLabelText(first,look.link),codeDefaults)} alt={`QR code of ${designCode(first)}`} class={tall?'w-full':'w-24 shrink-0'}/>
   {#if tall}<span class="pb-0.5 text-[11px] font-semibold" translate="no">{designCode(first)}</span>
   {:else}<span class="min-w-0 flex-1 text-xs leading-tight" translate="no"><span class="block text-sm font-semibold break-all">{designCode(first)}</span>{#each cadLabelLines(first,look) as text,i (i)}<span class="mt-0.5 line-clamp-2 break-words">{text}</span>{/each}</span>{/if}
  </div></div>{/if}
  <div class="grid gap-3 sm:grid-cols-2">
   <label class="grid gap-1.5"><span class="label">Sticker size</span><NativeSelect class="w-full" bind:value={look.size}>{#each Object.entries(cadLabelSizes) as [id,s] (id)}<option value={id}>{s.label}</option>{/each}</NativeSelect></label>
   <label class="grid gap-1.5"><span class="label">Paper</span><NativeSelect class="w-full" value={look.sheet?'sheet':'roll'} onchange={e=>look.sheet=e.currentTarget.value==='sheet'}><option value="sheet">A4 sheet, to cut</option><option value="roll">Label roll, one a page</option></NativeSelect></label>
   <label class="grid gap-1.5"><span class="label">Copies of each</span><Input type="number" min={1} max={50} step={1} bind:value={look.copies}/></label>
   <label class="grid gap-1.5"><span class="label">The QR code holds</span><NativeSelect class="w-full" value={look.link?'link':'id'} onchange={e=>look.link=e.currentTarget.value==='link'}><option value="id">The design’s ID (smallest code)</option><option value="link">A link any phone opens</option></NativeSelect></label>
  </div>
  {#if !tall}<div class="flex flex-wrap gap-x-5 gap-y-2.5 text-sm"><label class="flex items-center gap-2"><Switch size="sm" bind:checked={look.name}/>Name</label><label class="flex items-center gap-2"><Switch size="sm" bind:checked={look.weight}/>Weight</label><label class="flex items-center gap-2"><Switch size="sm" bind:checked={look.category}/>Category</label></div>{/if}
  <div class="flex flex-wrap items-center justify-end gap-2"><span class="label mr-auto text-sm">{items.length*copies===1?'1 sticker':`${items.length*copies} stickers`}</span><Button variant="outline" disabled={busy} onclick={()=>void make(false)}><Download data-icon="inline-start"/>PDF</Button><Button disabled={busy} onclick={()=>void make(true)}><Printer data-icon="inline-start"/>Print</Button></div>
 </div></Dialog.Content></Dialog.Root>
