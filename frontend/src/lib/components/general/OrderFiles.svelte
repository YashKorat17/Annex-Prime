<script lang="ts">
 import { Camera, Download, ExternalLink, Paperclip, Plus, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as AlertDialog from '$lib/components/ui/alert-dialog';
 import { Button, buttonVariants } from '$lib/components/ui/button';
 import { Spinner } from '$lib/components/ui/spinner';
 import FileGlyph from './FileGlyph.svelte';
 import { chosen, droparea } from '$lib/dropfiles';
 import { viewImages } from '$lib/imageview.svelte';
 import { fitting, isPhoto, mostOrderFiles, opensHere, orderFileTypes, orderFileUrl, sendOrderFiles } from '$lib/orderfiles';
 import type { StorageItem } from '$lib/storage';
 import { bytes, dateLabel, imageSrc, type ERPRecord, type OrderFile } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The photos and documents of an order, on its page and in its form. On a saved order a file goes up as soon as it is chosen or
 // dropped here. A new order has nowhere to keep it yet: its files wait in the form (waiting) and go up once it is saved.
 let {order,store,writable=false,waiting=$bindable([])}:{order?:ERPRecord;store?:WorkspaceStore;writable?:boolean;waiting?:File[]}=$props();
 interface Shown { key:string; name:string; type:string; size:number; note:string; src:string; file?:OrderFile }
 // A waiting photo is shown from the device; its address is given back when the photo is taken off or the form closes.
 let looks=$state<Record<string,string>>({});
 const keyOf=(f:File)=>`${f.name}/${f.size}/${f.lastModified}`;
 $effect(()=>{const made:Record<string,string>={};for(const f of waiting)if(isPhoto(f))made[keyOf(f)]=URL.createObjectURL(f);looks=made;return()=>{for(const url of Object.values(made))URL.revokeObjectURL(url)}});
 let shown=$derived<Shown[]>(order?(order.files??[]).map(f=>({key:f.id,name:f.name,type:f.type,size:f.size,note:[dateLabel(f.at),f.by].filter(Boolean).join(' · '),src:isPhoto(f)?imageSrc(f.id,true):'',file:f}))
  :waiting.map(f=>({key:keyOf(f),name:f.name,type:f.type,size:f.size,note:'Goes up when the order is saved',src:looks[keyOf(f)]??''})));
 let photos=$derived(shown.filter(f=>isPhoto(f))),documents=$derived(shown.filter(f=>!isPhoto(f)));
 let over=$state(false),busy=$state(false),at=$state(0),all=$state(0),leaving=$state<OrderFile|null>(null);
 async function add(files:File[]){
  if(!writable||busy)return;
  // The same file chosen twice waits once.
  const fresh=order?files:files.filter((f,i)=>!waiting.some(w=>keyOf(w)===keyOf(f))&&files.findIndex(x=>keyOf(x)===keyOf(f))===i),good=fitting(fresh,mostOrderFiles-shown.length);
  if(!good.length)return;
  if(!order){waiting=[...waiting,...good];return}
  if(!store)return;
  busy=true;at=0;all=good.length;
  try{const sent=await sendOrderFiles(store,order,good,n=>at=n);if(sent)toast.success(sent===1?'Added to the order':`${sent} files added to the order`)}finally{busy=false}
 }
 const pick=(e:Event)=>{const input=e.currentTarget as HTMLInputElement,files=chosen(input.files).map(d=>d.file);input.value='';void add(files)};
 function takeOff(f:Shown){if(f.file)leaving=f.file;else waiting=waiting.filter(w=>keyOf(w)!==f.key)}
 async function remove(){
  const f=leaving;leaving=null;if(!f||!order||!store)return;busy=true;all=0;
  try{toast.success((await store.removeOrderFile(order.id,f.id)).message)}catch(e){toast.error((e as Error).message)}finally{busy=false}
 }
 const see=(i:number)=>order?viewImages(photos.map(p=>p.key),i,order.code):undefined;
</script>

<section class={['grid gap-3 rounded-lg',over&&'outline-foreground outline-2 outline-offset-4 outline-dashed']} aria-label="Photos and documents" {@attach writable&&droparea(files=>void add(files.map(d=>d.file)),on=>over=on)}>
 <div class="flex flex-wrap items-center gap-2"><h3 class="flex items-center gap-2 font-medium"><Paperclip class="text-muted-foreground size-4"/><span>Photos and documents</span>{#if shown.length}<span class="label tabular-nums">{shown.length}</span>{/if}</h3>
  {#if writable&&shown.length<mostOrderFiles}<div class="no-print ml-auto flex flex-wrap items-center gap-2">
   {#if busy}<span class="label flex items-center gap-2 text-sm tabular-nums" role="status"><Spinner/>{#if all}Uploading {at+1} of {all}…{/if}</span>{/if}
   <!-- A phone or tablet opens its camera straight away; a computer has none to open. -->
   <label class={[buttonVariants({variant:'outline',size:'sm'}),'hidden cursor-pointer focus-within:ring-2 pointer-coarse:inline-flex',busy&&'pointer-events-none opacity-50']}><Camera data-icon="inline-start"/>Take photo<input type="file" accept="image/*" capture="environment" class="sr-only" disabled={busy} onchange={pick}/></label>
   <label class={[buttonVariants({variant:'outline',size:'sm'}),'cursor-pointer focus-within:ring-2',busy&&'pointer-events-none opacity-50']}><Plus data-icon="inline-start"/>Add files<input type="file" accept={orderFileTypes} multiple class="sr-only" disabled={busy} aria-label="Add photos or documents" onchange={pick}/></label>
  </div>{/if}</div>
 {#if photos.length}<ul class="grid grid-cols-3 gap-2 sm:grid-cols-[repeat(auto-fill,7rem)]">{#each photos as p,i (p.key)}<li class="relative aspect-square overflow-hidden rounded-md border">
  {#if order}<button type="button" class="block size-full cursor-zoom-in" aria-label={`Photo ${i+1} full size`} title={p.name} onclick={()=>see(i)}><img src={p.src} alt={p.name} loading="lazy" decoding="async" class="size-full object-cover"/></button>
  {:else if p.src}<img src={p.src} alt={p.name} title={p.name} decoding="async" class="size-full object-cover"/>{/if}
  {#if writable}<button type="button" class="no-print absolute top-1 right-1 grid size-6 place-items-center rounded-full bg-black/70 text-white pointer-coarse:size-8" disabled={busy} aria-label={`Remove photo ${i+1}`} title="Remove" onclick={()=>takeOff(p)}><X class="size-3.5"/></button>{/if}
 </li>{/each}</ul>{/if}
 {#if documents.length}<ul class="divide-y rounded-md border">{#each documents as d (d.key)}<li class="flex items-center gap-3 px-3 py-2">
  <FileGlyph item={{type:'file',name:d.name,mime:d.type} as StorageItem} class="text-muted-foreground size-5 shrink-0"/>
  <span class="min-w-0 flex-1"><span class="block truncate font-medium" translate="no" title={d.name}>{d.name}</span><span class="label block truncate text-sm"><span translate="no">{bytes(d.size)}</span> · <span>{d.note}</span></span></span>
  <span class="no-print flex shrink-0 items-center gap-1">
   {#if order&&d.file}{#if opensHere(d.file)}<Button size="icon-sm" variant="ghost" href={orderFileUrl(order.id,d.key,true)} target="_blank" rel="noopener" aria-label={`Open ${d.name}`} title="Open"><ExternalLink/></Button>{/if}
    <Button size="icon-sm" variant="ghost" href={orderFileUrl(order.id,d.key)} download={d.name} aria-label={`Download ${d.name}`} title="Download"><Download/></Button>{/if}
   {#if writable}<Button size="icon-sm" variant="ghost" disabled={busy} aria-label={`Remove ${d.name}`} title="Remove" onclick={()=>takeOff(d)}><X/></Button>{/if}
  </span>
 </li>{/each}</ul>{/if}
 {#if !shown.length}<p class="label text-sm">{writable?'The customer’s design, a signed slip, a measurement: photos, PDF, Word, Excel or text files, up to 25 MB each.':'No photos or documents.'}</p>{/if}
</section>

<AlertDialog.Root open={!!leaving} onOpenChange={o=>{if(!o)leaving=null}}><AlertDialog.Content>
 <AlertDialog.Header><AlertDialog.Title>Remove this file?</AlertDialog.Title><AlertDialog.Description><span class="font-medium break-all" translate="no">{leaving?.name}</span> <span>It is taken off the order and deleted. This cannot be undone.</span></AlertDialog.Description></AlertDialog.Header>
 <AlertDialog.Footer><AlertDialog.Cancel>Keep it</AlertDialog.Cancel><AlertDialog.Action onclick={()=>void remove()}>Remove</AlertDialog.Action></AlertDialog.Footer>
</AlertDialog.Content></AlertDialog.Root>
