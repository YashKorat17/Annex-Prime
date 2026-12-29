<script lang="ts">
 import { onDestroy, untrack } from 'svelte';
 import { FileBox, ImagePlus, Plus, WandSparkles, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Progress } from '$lib/components/ui/progress';
 import { Textarea } from '$lib/components/ui/textarea';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 import FolderPicker from './FolderPicker.svelte';
 import PictureTiles from './PictureTiles.svelte';
 import WhoSees from './WhoSees.svelte';
 import { api, type Reply } from '$lib/api';
 import { cadImages, cadProblem, isCad, type CadSource } from '$lib/cadimage';
 import { droparea } from '$lib/dropfiles';
 import { uploadFile, type Counted, type StorageItem } from '$lib/storage';
 import { bytes, imageSrc } from '$lib/types';
 import { mostPictures } from '$lib/uploads.svelte';
 import { title } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // A file's details: its category, finished weight, size (X, Y and Z in mm, each optional), stones, description and pictures, as a
 // CAD design needs them. With no item it first uploads one (into parentId), then keeps the details on it. The CAD Designer opens it as a
 // design (cad), in the category being looked at: there the category is one of the CAD Designer's own, picked from their list. home is
 // the place outside every folder, boss the owner. A new file is dropped or chosen, goes in a folder, and is private or public.
 let {store,item=null,parentId='',home='',homeClosed=false,boss=false,categories=[],category='',cad=false,onclose,onsaved}:{store:WorkspaceStore;item?:StorageItem|null;parentId?:string;home?:string;homeClosed?:boolean;boss?:boolean;categories?:Counted[];category?:string;cad?:boolean;onclose:()=>void;onsaved:(folder?:string)=>void}=$props();
 const shapes=['Round','Princess','Oval','Cushion','Pear','Marquise','Emerald','Radiant','Asscher','Heart','Baguette','Taper Baguette','Trillion'];
 type Row={shape:string;size:string;pieces?:number;carat?:number};
 const blank=():Row=>({shape:'Round',size:''});
 const axes=['x','y','z'] as const;
 // svelte-ignore state_referenced_locally
 const s=item?.specs;
 // svelte-ignore state_referenced_locally
 let form=$state<{name:string;category:string;notes:string;weight?:number;x?:number;y?:number;z?:number;stones:Row[]}>({name:item?.name??'',category:s?.category??category,notes:s?.notes??'',weight:s?.weightMg?s.weightMg/1000:undefined,x:s?.xUm?s.xUm/1000:undefined,y:s?.yUm?s.yUm/1000:undefined,z:s?.zUm?s.zUm/1000:undefined,stones:s?.stones?.length?s.stones.map(r=>({shape:r.shape??'',size:r.size??'',pieces:r.pieces,carat:r.caratMilli?r.caratMilli/1000:undefined})):[blank()]});
 let file=$state<File|null>(null);let percent=$state(-1);let busy=$state(false);
 // The file once it is up: a detail the server refuses does not send it again.
 let sent=$state<StorageItem|null>(null);
 let folder=$state(untrack(()=>parentId||home));let closed=$state(false);let hide=$state(false);let over=$state(false);
 // The pictures in their order, the main one first. A 3D file's are drawn here from four angles as soon as the file is chosen; such a one
 // waits with its blob and goes up with the details, unless it is taken off before.
 type Pic={key:string;src:string;id?:string;blob?:Blob};
 const kept=(id:string):Pic=>({key:id,id,src:imageSrc(id,true)});
 // svelte-ignore state_referenced_locally
 let pics=$state.raw<Pic[]>((s?.images??[]).map(kept));
 let drawing=$state(false);let undrawn=$state('');let picture:Promise<void>=Promise.resolve();
 let drawable=$derived(!!item&&!pics.some(p=>p.blob)&&!cadProblem(item));
 const letGo=(p?:Pic)=>{if(p?.blob)URL.revokeObjectURL(p.src)};
 function noDrawn(){pics.forEach(letGo);pics=pics.filter(p=>!p.blob)}
 onDestroy(noDrawn);
 async function draw(from:CadSource){noDrawn();undrawn='';drawing=true;const still=()=>!(from instanceof File)||from===file;
  try{const blobs=await cadImages(from,/silver/i.test(`${form.category} ${from.name}`)?'silver':'gold');
   if(still())pics=[...pics,...blobs.slice(0,mostPictures-pics.length).map(blob=>{const src=URL.createObjectURL(blob);return {key:src,src,blob}})]}
  catch(e){if(still())undrawn=(e as Error).message}finally{if(still())drawing=false}}
 function choose(p?:File){if(!p||sent)return;file=p;form.name=p.name;noDrawn();undrawn='';drawing=false;if(isCad(p.name))picture=draw(p)}
 // Categories used so far, then AnnexOne's own, offered as it is typed.
 let offered=$derived([...new Set([...categories.map(c=>c.name),...store.categories])].filter(Boolean));
 async function addPictures(e:Event&{currentTarget:HTMLInputElement}){const input=e.currentTarget,files=[...(input.files??[])];input.value='';busy=true;
  try{const ids=await Promise.all(files.slice(0,mostPictures-pics.length).map(p=>store.addImage(p,'cad')));pics=[...pics,...ids.map(kept)]}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function save(e:SubmitEvent){e.preventDefault();
  const um=(mm?:number)=>Math.round((mm||0)*1000);
  const specs=()=>({category:form.category,notes:form.notes,weightMg:Math.round((form.weight||0)*1000),xUm:um(form.x),yUm:um(form.y),zUm:um(form.z),images:pics.flatMap(p=>p.id??[]),stones:form.stones.filter(r=>r.size.trim()||r.pieces).map(r=>({shape:r.shape,size:r.size,pieces:Math.round(r.pieces||0),caratMilli:Math.round((r.carat||0)*1000)}))});
  let on=item??sent;const f=file;
  if(!on&&!f){toast.error('Choose the file');return}
  busy=true;
  try{
   if(!on&&f){percent=0;on=sent=await uploadFile(f,{parentId:folder,hide:hide&&!closed},n=>percent=Math.min(99,Math.floor(n*100/f.size)));percent=100}
   // The file may be up before its pictures are drawn. One that is up already is not sent again if the details are refused.
   await picture;
   const name=form.name.replace(/\.[a-z0-9]{2,5}$/i,'');
   await Promise.all(pics.map(async(p,n)=>{if(!p.blob)return;const id=await store.addImage(new File([p.blob],`${name} ${n+1}.jpg`,{type:'image/jpeg'}),'cad');pics=pics.map(x=>x===p?kept(id):x);letGo(p)}));
   const r=await api<Reply<StorageItem>>(`/storage/${on!.id}`,'PATCH',{name:form.name.trim()||on!.name,specs:specs()});
   toast.success(r.message);onsaved(item?undefined:folder);onclose()}
  catch(err){toast.error((err as Error).message);if(sent)onsaved()}finally{busy=false;percent=-1}}
 async function clear(){if(!item)return;busy=true;try{toast.success((await api<Reply>(`/storage/${item.id}`,'PATCH',{noSpecs:true})).message);onsaved();onclose()}catch(err){toast.error((err as Error).message)}finally{busy=false}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v&&percent<0)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>{item?cad?'Design details':'File details':cad?'Upload a design':'Upload with details'}</Dialog.Title><Dialog.Description>{item?(s?.code?`${s.code}. These show with the file to everyone who sees it.`:'These show with the file to everyone who sees it.'):'A CAD file or any other, of up to 2 GB. A 3D file gets its pictures by itself.'}</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={save}>
  {#if !item}<label {@attach droparea(d=>choose(d[0].file),on=>over=on)} class={['hover:bg-muted/50 grid cursor-pointer justify-items-center gap-1 rounded-2xl border-2 border-dashed px-4 py-6 text-center',over&&'border-foreground bg-muted']}><FileBox class="text-muted-foreground size-7"/><span class="font-medium break-all" translate="no">{file?.name??'Drop the file here, or choose it'}</span><span class="label">{file?bytes(file.size):'3DM, STL, OBJ, STEP, a ZIP of several, a photo…'}</span><input type="file" class="sr-only" disabled={!!sent} onchange={e=>choose(e.currentTarget.files?.[0])}/></label>
   {#if !sent}<FolderPicker {cad} {home} {homeClosed} bind:value={folder} bind:closed/><WhoSees bind:hide {closed} {boss}/>{/if}{/if}
  <div class="grid gap-4 sm:grid-cols-2"><label class="grid gap-1.5 sm:col-span-2"><span class="label">File name</span><Input bind:value={form.name} required maxlength={200}/></label>
   {#if cad}<div class="grid gap-1.5"><span class="label">Category</span><CadCategoryPicker {categories} bind:value={form.category}/></div>
   {:else}<label class="grid gap-1.5"><span class="label">Category</span><Input bind:value={form.category} maxlength={60} list="file-categories" placeholder="Ring, Pendant, Earrings…" oninput={title}/><datalist id="file-categories">{#each offered as c (c)}<option value={c}></option>{/each}</datalist></label>{/if}
   <label class="grid gap-1.5"><span class="label">Finished weight (g, optional)</span><Input type="number" min="0" step="0.001" bind:value={form.weight}/></label>
   <fieldset class="grid gap-1.5 sm:col-span-2"><legend class="label mb-1.5">Size in mm: X, Y and Z (optional, any of them)</legend><div class="grid grid-cols-3 gap-2">{#each axes as k (k)}<Input type="number" min="0" max="1000" step="0.001" aria-label={`${k.toUpperCase()} in mm`} placeholder={k.toUpperCase()} bind:value={form[k]}/>{/each}</div></fieldset></div>
  <fieldset class="grid gap-2"><legend class="label mb-1">Diamonds and stones</legend>
   {#each form.stones as r,i (r)}<div class="grid grid-cols-[1fr_1fr_auto] gap-2 sm:grid-cols-[1.2fr_1.2fr_0.8fr_0.8fr_auto]"><Input aria-label="Shape" list="stone-shapes" placeholder="Shape" maxlength={40} bind:value={r.shape}/><Input aria-label="Size" placeholder="Size: 1.20 mm" maxlength={40} bind:value={r.size}/><Button type="button" variant="ghost" size="icon" class="sm:order-last" aria-label="Remove this stone" onclick={()=>form.stones.splice(i,1)}><X/></Button><Input aria-label="Pieces" type="number" min="1" step="1" placeholder="Pieces" required={!!r.size.trim()} bind:value={r.pieces}/><Input aria-label="Carats" type="number" min="0" step="0.001" placeholder="Carats" bind:value={r.carat}/></div>{/each}
   <datalist id="stone-shapes">{#each shapes as n (n)}<option value={n}></option>{/each}</datalist>
   <Button type="button" variant="outline" size="sm" class="justify-self-start" onclick={()=>form.stones.push(blank())}><Plus data-icon="inline-start"/>Add a size</Button></fieldset>
  <label class="grid gap-1.5"><span class="label">Description</span><Textarea rows={3} maxlength={4000} bind:value={form.notes}/></label>
  <div class="grid gap-1.5"><span class="label">Pictures ({pics.length} of {mostPictures})</span>
   <PictureTiles pictures={pics} {busy} onmain={i=>pics=[pics[i],...pics.filter((_,n)=>n!==i)]} onremove={i=>{letGo(pics[i]);pics=pics.filter((_,n)=>n!==i)}}>
    {#if drawing}<div class="text-muted-foreground grid size-24 animate-pulse place-items-center rounded-md border text-xs" role="status">Drawing…</div>{/if}
    {#if pics.length<mostPictures}<label class="hover:bg-muted grid size-24 cursor-pointer place-items-center rounded-md border border-dashed"><ImagePlus class="text-muted-foreground size-5"/><span class="sr-only">Add pictures</span><input type="file" accept="image/*" multiple class="sr-only" onchange={addPictures}/></label>{/if}
   </PictureTiles>
   {#if pics.length>1}<p class="label text-xs">The main picture shows first everywhere. The star on another makes that one the main.</p>{/if}
   {#if drawable&&!drawing&&pics.length<mostPictures}{const it=$derived(item)}<Button type="button" variant="outline" size="sm" class="justify-self-start" disabled={busy} onclick={()=>{if(it)picture=draw(it)}}><WandSparkles data-icon="inline-start"/>Draw 4 pictures</Button>{/if}
   {#if undrawn}<p class="label text-sm">{undrawn}</p>{/if}</div>
  {#if percent>=0}<div class="grid gap-1"><Progress value={percent}/><p class="label">{percent<100?`Uploading · ${percent}%`:'Saving…'}</p></div>{/if}
  <div class="flex flex-wrap justify-end gap-2">{#if s}<Button type="button" variant="ghost" class="mr-auto" disabled={busy} onclick={clear}>Remove details</Button>{/if}<Button type="submit" disabled={busy||(!item&&cad&&!folder)}>{item?'Save details':'Upload'}</Button></div>
 </form></Dialog.Content></Dialog.Root>
