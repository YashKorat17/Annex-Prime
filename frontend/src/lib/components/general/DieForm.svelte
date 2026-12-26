<script lang="ts">
 import { onMount, untrack } from 'svelte';
 import { Check, FileBox, Images, Package, Search, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 import Combobox from './Combobox.svelte';
 import { api, type Reply } from '$lib/api';
 import { designName, designPictures, type Die, type DieInput } from '$lib/dies';
 import { designCode, type Counted, type StorageItem, type StorageList } from '$lib/storage';
 import { canRead, imageSrc } from '$lib/types';
 import { title, titleWords } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Adding or changing a die: its name first, then its code, category, the CAD designs it was made from, its photos and the products it
 // makes. Photos come from the CAD files alone: the pictures sent up with a design, or drawn from its shape as it was uploaded. The die
 // names a picture by its ID and nothing is copied, so dies and CAD files share one set. designs are the die's linked ones, or the design
 // a new die is started from.
 let {store,die=null,designs=[],categories,onclose,onsaved}:{store:WorkspaceStore;die?:Die|null;designs?:StorageItem[];categories:Counted[];onclose:()=>void;onsaved:(die:Die)=>void}=$props();
 const most=12;
 let form=$state(untrack(()=>({name:die?.name??'',code:die?.code??'',category:die?.category??'',images:[...(die?.images??[])],productIds:[...(die?.productIds??[])]})));
 let linked=$state.raw<StorageItem[]>([]);let all=$state.raw<StorageItem[]>([]);let loading=$state(true);
 let busy=$state(false);let error=$state('');let designPick=$state('');let productPick=$state('');let productCategory=$state('');
 // The first design fills in what is still blank: the die's name and category, and its photos.
 function link(d:StorageItem,photos=true){if(linked.some(x=>x.id===d.id))return;linked=[...linked,d];
  if(!form.name.trim())form.name=titleWords(designName(d));if(!form.category&&d.specs?.category)form.category=d.specs.category;
  if(photos&&!form.images.length)form.images=designPictures(d).slice(0,most)}
 // A die that is being changed keeps its own words and photos, whatever its designs say.
 untrack(()=>{if(die)linked=designs;else designs.forEach(d=>link(d))});
 onMount(()=>{api<Reply<StorageList>>('/storage?parent=cad&within=cad&state=all').then(r=>{all=r.data.items.filter(i=>i.type==='file')}).catch(e=>toast.error((e as Error).message)).finally(()=>loading=false)});
 const none='No category';
 const byGroup=(a:{group:string;label:string},b:{group:string;label:string})=>(a.group===none?1:0)-(b.group===none?1:0)||a.group.localeCompare(b.group,'en',{sensitivity:'base'})||a.label.localeCompare(b.label,'en',{sensitivity:'base',numeric:true});
 let designOptions=$derived(all.filter(d=>!linked.some(x=>x.id===d.id)).map(d=>({value:d.id,label:designName(d),group:d.specs?.category||none,hint:designCode(d),text:`${d.name} ${designCode(d)} ${d.specs?.category??''}`,exact:[designCode(d)]})).sort(byGroup));
 let bare=$derived(linked.filter(d=>!designPictures(d).length));
 let mayProducts=$derived(canRead(store.user?.role??'','products'));
 let products=$derived(new Map(store.records.filter(r=>r.kind==='products'&&!r.is_delete).map(r=>[r.id,r])));
 // Products stand under their categories; the box beside the search leaves one category's alone.
 let productCategories=$derived.by(()=>{const n=new Map<string,number>();for(const p of products.values())if(p.category)n.set(p.category,(n.get(p.category)??0)+1);return [...n].map(([name,count])=>({name,count})).sort((a,b)=>a.name.localeCompare(b.name,'en',{sensitivity:'base'}))});
 let productOptions=$derived([...products.values()].filter(p=>!form.productIds.includes(p.id)&&(!productCategory||p.category===productCategory)).map(p=>({value:p.id,label:p.name,group:p.category||none,hint:[p.code,p.metal].filter(Boolean).join(' · '),text:`${p.name} ${p.code} ${p.qrCode} ${p.category} ${p.metal}`,exact:[p.code,p.qrCode].filter(Boolean)})).sort(byGroup));
 // The box empties once what was picked is on the die, ready for the next one.
 function pickDesign(id:string){const d=all.find(x=>x.id===id);if(d)link(d);queueMicrotask(()=>designPick='')}
 function pickProduct(id:string){if(id&&!form.productIds.includes(id))form.productIds.push(id);queueMicrotask(()=>productPick='')}
 // The CAD files' pictures to choose from: those of the linked files first, then the rest, newest file first.
 let picking=$state(false);let q=$state('');let pictureCategory=$state('');let limit=$state(48);
 let pictures=$derived.by(()=>{const on=new Set(linked.map(d=>d.id)),seen=new Set<string>(),words=q.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return [...linked,...all.filter(d=>!on.has(d.id)).sort((a,b)=>b.createdAt.localeCompare(a.createdAt))].filter(d=>(!pictureCategory||d.specs?.category===pictureCategory)&&(t=>words.every(w=>t.includes(w)))(`${d.name} ${designCode(d)} ${d.specs?.category??''}`.toLowerCase()))
   .flatMap(d=>designPictures(d).filter(id=>!seen.has(id)&&seen.add(id)).map(id=>({id,design:d})))});
 let pictureCategories=$derived.by(()=>{const n=new Map<string,number>();for(const d of all){const c=d.specs?.category,k=designPictures(d).length;if(c&&k)n.set(c,(n.get(c)??0)+k)}return [...n].map(([name,count])=>({name,count})).sort((a,b)=>a.name.localeCompare(b.name,'en',{sensitivity:'base'}))});
 // A picture taken from a design links that design too, so the die leads to the file its photo came from.
 function toggle(p:{id:string;design:StorageItem}){const i=form.images.indexOf(p.id);if(i>=0){form.images.splice(i,1);return}
  if(form.images.length>=most){toast.error(`A die has up to ${most} photos`);return}form.images.push(p.id);link(p.design,false)}
 async function save(e:SubmitEvent){e.preventDefault();error='';busy=true;
  const input:DieInput={name:form.name.trim(),code:form.code.trim(),category:form.category,images:form.images,designIds:linked.map(d=>d.id),productIds:form.productIds};
  try{const r=await api<Reply<Die>>(die?`/dies/${die.id}`:'/dies',die?'PATCH':'POST',input);toast.success(r.message);onsaved(r.data)}
  catch(err){error=(err as Error).message}finally{busy=false}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v&&!busy)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl"><Dialog.Header><Dialog.Title>{die?'Edit the die':'Add a die'}</Dialog.Title><Dialog.Description>Only the name is needed. The rest can be filled in now or later.</Dialog.Description></Dialog.Header>
 <form class="grid gap-5" onsubmit={save}>
  <div class="grid gap-4 sm:grid-cols-2">
   <label class="grid gap-1.5 sm:col-span-2"><span class="label">Name</span><Input class="h-11 text-base" bind:value={form.name} required maxlength={120} autocomplete="off" placeholder="Peacock Ring" oninput={title}/></label>
   <div class="grid gap-1.5"><span class="label">Category</span><CadCategoryPicker {categories} bind:value={form.category} of={['die','dies']}/></div>
   <label class="grid gap-1.5"><span class="label">Code</span><Input bind:value={()=>form.code,v=>form.code=v.toUpperCase()} maxlength={30} autocomplete="off" pattern="[A-Za-z0-9._\- ]*" title="Letters, digits, dashes, dots and underscores" placeholder="Left blank, the next number"/></label>
  </div>

  <div class="grid gap-2"><span class="label">CAD files</span>
   <Combobox label="CAD file" placeholder="Search a design by name, ID or category" options={designOptions} bind:value={designPick} onchange={pickDesign}/>
   {#if linked.length}<ul class="grid gap-1.5 sm:grid-cols-2">{#each linked as d (d.id)}{const pic=$derived(designPictures(d)[0])}<li class="flex min-w-0 items-center gap-2.5 rounded-md border p-1.5">
    {#if pic}<img src={imageSrc(pic,true)} alt="" loading="lazy" decoding="async" class="size-10 shrink-0 rounded object-cover"/>{:else}<span class="bg-muted text-muted-foreground grid size-10 shrink-0 place-items-center rounded"><FileBox class="size-5"/></span>{/if}
    <span class="min-w-0 flex-1" translate="no"><span class="block truncate font-medium">{d.name}</span><span class="label block truncate text-xs">{[designCode(d),d.specs?.category].filter(Boolean).join(' · ')}</span></span>
    <Button type="button" size="icon-sm" variant="ghost" aria-label={`Unlink ${d.name}`} title="Unlink" onclick={()=>linked=linked.filter(x=>x.id!==d.id)}><X/></Button></li>{/each}</ul>{/if}
  </div>

  <div class="grid gap-2"><div class="flex flex-wrap items-center justify-between gap-2"><span class="label">Photos ({form.images.length} of {most})</span><Button type="button" size="sm" variant="outline" aria-expanded={picking} onclick={()=>picking=!picking}><Images data-icon="inline-start"/>{picking?'Close CAD file images':'Import from CAD file images'}</Button></div>
   {#if form.images.length}<div class="flex flex-wrap gap-2">{#each form.images as id,i (id)}<div class="relative size-20 overflow-hidden rounded-md border"><img src={imageSrc(id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/><button type="button" class="absolute top-0.5 right-0.5 grid size-6 place-items-center rounded-full bg-black/70 text-white" aria-label="Remove this photo" onclick={()=>form.images.splice(i,1)}><X class="size-3.5"/></button></div>{/each}</div>{/if}
   {#if picking}<div class="grid gap-2 rounded-lg border p-2.5">
    <div class="grid gap-2 sm:grid-cols-[1fr_14rem]"><label class="relative min-w-0"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" placeholder="Search a CAD file" aria-label="Search the CAD file images" bind:value={q} oninput={()=>limit=48} onkeydown={e=>{if(e.key==='Enter')e.preventDefault()}}/></label>
     <CadCategoryPicker categories={pictureCategories} bind:value={pictureCategory} placeholder="All categories" of={['picture','pictures']} onchange={()=>limit=48}/></div>
    {#if pictures.length}<div class="grid max-h-72 grid-cols-3 gap-2 overflow-y-auto sm:grid-cols-6">{#each pictures.slice(0,limit) as p (p.id)}{const on=$derived(form.images.includes(p.id))}<button type="button" aria-pressed={on} class="group grid min-w-0 cursor-pointer gap-1 text-left" title={p.design.name} onclick={()=>toggle(p)}>
      <span class={['relative block aspect-square overflow-hidden rounded-md border',on&&'border-foreground ring-1 ring-foreground']}><img src={imageSrc(p.id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/>{#if on}<span class="absolute top-1 right-1 grid size-5 place-items-center rounded-full bg-black text-white"><Check class="size-3.5"/></span>{/if}</span>
      <span class="label truncate text-xs" translate="no">{designName(p.design)}</span></button>{/each}</div>
     {#if pictures.length>limit}<Button type="button" size="sm" variant="ghost" class="justify-self-center" onclick={()=>limit+=96}>Show more ({pictures.length-limit})</Button>{/if}
    {:else}<p class="label py-6 text-center text-sm">{loading?'Loading…':q||pictureCategory?'No picture matches':'No CAD file has a picture yet. Upload one in the CAD Designer: its picture is drawn by itself.'}</p>{/if}
   </div>{/if}
   {#if bare.length}<p class="label text-xs">{bare.length===1?'A linked CAD file has':'Some linked CAD files have'} no picture yet. Draw it in the <a class="underline" href="/cad">CAD Designer</a>.</p>{/if}
  </div>

  {#if mayProducts}<div class="grid gap-2"><span class="label">Products made with it</span>
   <div class="grid gap-2 sm:grid-cols-[14rem_1fr]"><CadCategoryPicker label="Product category" categories={productCategories} bind:value={productCategory} placeholder="All categories" of={['product','products']}/>
    <Combobox label="Product" placeholder="Search a product by name or code" options={productOptions} bind:value={productPick} onchange={pickProduct}/></div>
   {#if form.productIds.length}<ul class="flex flex-wrap gap-1.5">{#each form.productIds as id,i (id)}{const p=$derived(products.get(id))}{#if p}<li class="flex max-w-full items-center gap-1.5 rounded-md border py-0.5 pr-0.5 pl-2 text-sm"><Package class="text-muted-foreground size-3.5 shrink-0"/><span class="truncate" translate="no">{p.name}</span>{#if p.category}<span class="label shrink-0 text-xs" translate="no">{p.category}</span>{/if}<Button type="button" size="icon-sm" variant="ghost" class="size-7" aria-label={`Unlink ${p.name}`} title="Unlink" onclick={()=>form.productIds.splice(i,1)}><X/></Button></li>{/if}{/each}</ul>{/if}
  </div>{/if}
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" disabled={busy} onclick={onclose}>Cancel</Button><Button type="submit" disabled={busy||!form.name.trim()}>{busy?'Please wait…':'Save'}</Button></div>
 </form></Dialog.Content></Dialog.Root>
