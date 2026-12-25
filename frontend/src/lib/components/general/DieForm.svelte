<script lang="ts">
 import { onMount, untrack } from 'svelte';
 import { Camera, FileBox, ImagePlus, Package, Plus, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 import Combobox from './Combobox.svelte';
 import { api, type Reply } from '$lib/api';
 import { cadImage, cadProblem } from '$lib/cadimage';
 import { designName, designPictures, type Die, type DieInput } from '$lib/dies';
 import { designCode, type Counted, type StorageItem, type StorageList } from '$lib/storage';
 import { canRead, imageSrc } from '$lib/types';
 import { title, titleWords } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Adding or changing a die: its name, code, category, the CAD designs it was made from, its photos and the products it makes. Photos of a
 // linked design are offered beside those sent up here; one taken from there is the design's own picture, named by the die and not
 // copied. designs are the die's linked ones, or the design a new die is started from.
 let {store,die=null,designs=[],categories,onclose,onsaved}:{store:WorkspaceStore;die?:Die|null;designs?:StorageItem[];categories:Counted[];onclose:()=>void;onsaved:(die:Die)=>void}=$props();
 const most=12;
 let form=$state(untrack(()=>({name:die?.name??'',code:die?.code??'',category:die?.category??'',images:[...(die?.images??[])],productIds:[...(die?.productIds??[])]})));
 let linked=$state.raw<StorageItem[]>([]);let all=$state.raw<StorageItem[]>([]);
 let busy=$state(false);let error=$state('');let designPick=$state('');let productPick=$state('');
 // The first design fills in what is still blank: the die's name and category, and its photos.
 function link(d:StorageItem){if(linked.some(x=>x.id===d.id))return;linked=[...linked,d];
  if(!form.name.trim())form.name=titleWords(designName(d));if(!form.category&&d.specs?.category)form.category=d.specs.category;
  if(!form.images.length)form.images=designPictures(d).slice(0,most)}
 // A die that is being changed keeps its own words and photos, whatever its designs say.
 untrack(()=>{if(die)linked=designs;else designs.forEach(link)});
 onMount(()=>{api<Reply<StorageList>>('/storage?parent=cad&within=cad&state=all').then(r=>{all=r.data.items.filter(i=>i.type==='file')}).catch(e=>toast.error((e as Error).message))});
 let designOptions=$derived(all.filter(d=>!linked.some(x=>x.id===d.id)).map(d=>({value:d.id,label:designName(d),hint:[designCode(d),d.specs?.category].filter(Boolean).join(' · '),text:`${d.name} ${designCode(d)} ${d.specs?.category??''}`,exact:[designCode(d)]})));
 let offered=$derived(linked.flatMap(d=>designPictures(d).filter(id=>!form.images.includes(id)).map(id=>({id,from:designName(d)}))));
 // An STL or OBJ without a picture can have one drawn from its shape.
 let drawable=$derived(linked.filter(d=>!designPictures(d).length&&!cadProblem(d)));
 let mayProducts=$derived(canRead(store.user?.role??'','products'));
 let products=$derived(new Map(store.records.filter(r=>r.kind==='products'&&!r.is_delete).map(r=>[r.id,r])));
 let productOptions=$derived([...products.values()].filter(p=>!form.productIds.includes(p.id)).map(p=>({value:p.id,label:p.name,hint:[p.code,p.category,p.metal].filter(Boolean).join(' · '),text:`${p.name} ${p.code} ${p.qrCode} ${p.category} ${p.metal}`,exact:[p.code,p.qrCode].filter(Boolean)})));
 // The box empties once what was picked is on the die, ready for the next one.
 function pickDesign(id:string){const d=all.find(x=>x.id===id);if(d)link(d);queueMicrotask(()=>designPick='')}
 function pickProduct(id:string){if(id&&!form.productIds.includes(id))form.productIds.push(id);queueMicrotask(()=>productPick='')}
 function addPhoto(id:string){if(form.images.length>=most){toast.error(`A die has up to ${most} photos`);return}form.images.push(id)}
 async function upload(e:Event&{currentTarget:HTMLInputElement}){const input=e.currentTarget,files=[...(input.files??[])];input.value='';busy=true;
  try{form.images.push(...await Promise.all(files.slice(0,most-form.images.length).map(f=>store.addImage(f,'dies'))))}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 // The drawn picture is kept on the design for who may change it, so the design and the die show the same one.
 async function draw(d:StorageItem){busy=true;
  try{const blob=await cadImage(d,'gold'),id=await store.addImage(new File([blob],`${designName(d)}.jpg`,{type:'image/jpeg'}),d.canChange?'cad':'dies');
   if(d.canChange){const r=(await api<Reply<StorageItem>>(`/storage/${d.id}`,'PATCH',{specs:{...d.specs,images:[id]}})).data;linked=linked.map(x=>x.id===d.id?r:x)}
   addPhoto(id)}
  catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function save(e:SubmitEvent){e.preventDefault();error='';busy=true;
  const input:DieInput={name:form.name.trim(),code:form.code.trim(),category:form.category,images:form.images,designIds:linked.map(d=>d.id),productIds:form.productIds};
  try{const r=await api<Reply<Die>>(die?`/dies/${die.id}`:'/dies',die?'PATCH':'POST',input);toast.success(r.message);onsaved(r.data)}
  catch(err){error=(err as Error).message}finally{busy=false}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v&&!busy)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>{die?'Edit the die':'Add a die'}</Dialog.Title><Dialog.Description>Link its CAD files first: they fill in the name, the category and the photos.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={save}>
  <div class="grid gap-2"><span class="label">CAD files</span>
   <Combobox label="CAD file" placeholder="Search a design by name, ID or category" options={designOptions} bind:value={designPick} onchange={pickDesign}/>
   {#if linked.length}<ul class="grid gap-1.5">{#each linked as d (d.id)}{const pic=$derived(designPictures(d)[0])}<li class="flex min-w-0 items-center gap-2.5 rounded-md border p-1.5">
    {#if pic}<img src={imageSrc(pic,true)} alt="" loading="lazy" decoding="async" class="size-10 shrink-0 rounded object-cover"/>{:else}<span class="bg-muted text-muted-foreground grid size-10 shrink-0 place-items-center rounded"><FileBox class="size-5"/></span>{/if}
    <span class="min-w-0 flex-1" translate="no"><span class="block truncate font-medium">{d.name}</span><span class="label block truncate text-xs">{[designCode(d),d.specs?.category].filter(Boolean).join(' · ')}</span></span>
    <Button type="button" size="icon-sm" variant="ghost" aria-label={`Unlink ${d.name}`} title="Unlink" onclick={()=>linked=linked.filter(x=>x.id!==d.id)}><X/></Button></li>{/each}</ul>{/if}
  </div>
  <div class="grid gap-4 sm:grid-cols-2">
   <label class="grid gap-1.5"><span class="label">Name</span><Input bind:value={form.name} required maxlength={120} autocomplete="off" placeholder="Peacock Ring" oninput={title}/></label>
   <label class="grid gap-1.5"><span class="label">Code</span><Input bind:value={()=>form.code,v=>form.code=v.toUpperCase()} maxlength={30} autocomplete="off" pattern="[A-Za-z0-9._\- ]*" title="Letters, digits, dashes, dots and underscores" placeholder="Left blank, the next number"/></label>
   <div class="grid gap-1.5 sm:col-span-2"><span class="label">Category</span><CadCategoryPicker {categories} bind:value={form.category} of={['die','dies']}/></div>
  </div>
  <div class="grid gap-1.5"><span class="label">Photos ({form.images.length} of {most})</span>
   <div class="flex flex-wrap gap-2">{#each form.images as id,i (id)}<div class="relative size-20 overflow-hidden rounded-md border"><img src={imageSrc(id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/><button type="button" class="absolute top-0.5 right-0.5 grid size-6 place-items-center rounded-full bg-black/70 text-white" aria-label="Remove this photo" onclick={()=>form.images.splice(i,1)}><X class="size-3.5"/></button></div>{/each}
    {#if form.images.length<most}<label class="hover:bg-muted grid size-20 cursor-pointer place-items-center rounded-md border border-dashed"><ImagePlus class="text-muted-foreground size-5"/><span class="sr-only">Add photos</span><input type="file" accept="image/*" multiple class="sr-only" disabled={busy} onchange={upload}/></label>
    <label class="hover:bg-muted grid size-20 cursor-pointer place-items-center rounded-md border border-dashed sm:hidden"><Camera class="text-muted-foreground size-5"/><span class="sr-only">Take a photo</span><input type="file" accept="image/*" capture="environment" class="sr-only" disabled={busy} onchange={upload}/></label>{/if}</div>
   {#if offered.length||drawable.length}<div class="bg-muted/50 grid gap-1.5 rounded-md p-2"><span class="label text-xs">From the CAD files</span><div class="flex flex-wrap gap-2">
    {#each offered as o (o.id)}<button type="button" class="hover:border-foreground relative size-16 overflow-hidden rounded-md border" aria-label={`Add this photo of ${o.from}`} title={o.from} onclick={()=>addPhoto(o.id)}><img src={imageSrc(o.id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover opacity-80"/><span class="absolute right-0.5 bottom-0.5 grid size-5 place-items-center rounded-full bg-black/70 text-white"><Plus class="size-3.5"/></span></button>{/each}
    {#each drawable as d (d.id)}<Button type="button" size="sm" variant="outline" disabled={busy} onclick={()=>void draw(d)}><ImagePlus data-icon="inline-start"/>Draw <span class="max-w-32 truncate" translate="no">{designName(d)}</span></Button>{/each}
   </div></div>{/if}
  </div>
  {#if mayProducts}<div class="grid gap-2"><span class="label">Products made with it</span>
   <Combobox label="Product" placeholder="Search a product by name or code" options={productOptions} bind:value={productPick} onchange={pickProduct}/>
   {#if form.productIds.length}<ul class="flex flex-wrap gap-1.5">{#each form.productIds as id,i (id)}{const p=$derived(products.get(id))}{#if p}<li class="flex max-w-full items-center gap-1.5 rounded-md border py-0.5 pr-0.5 pl-2 text-sm"><Package class="text-muted-foreground size-3.5 shrink-0"/><span class="truncate" translate="no">{p.name}</span><Button type="button" size="icon-sm" variant="ghost" class="size-7" aria-label={`Unlink ${p.name}`} title="Unlink" onclick={()=>form.productIds.splice(i,1)}><X/></Button></li>{/if}{/each}</ul>{/if}
  </div>{/if}
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" disabled={busy} onclick={onclose}>Cancel</Button><Button type="submit" disabled={busy||!form.name.trim()}>{busy?'Please wait…':'Save'}</Button></div>
 </form></Dialog.Content></Dialog.Root>
