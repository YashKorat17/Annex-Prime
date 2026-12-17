<script lang="ts">
 import { untrack } from 'svelte';
 import { Download, FileBox, ImagePlus, Pencil, Plus, RefreshCw, RotateCcw, Search, Trash2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Progress } from '$lib/components/ui/progress';
 import { Textarea } from '$lib/components/ui/textarea';
 import { api, sendFile, type Reply } from '$lib/api';
 import { viewImages } from '$lib/imageview.svelte';
 import { bytes, dateLabel, grams, imageSrc } from '$lib/types';
 import { title } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Two pages over the same designs. /cad keeps them: the CAD file, pictures, category and the diamonds each takes. /wax (wax) is the
 // Wax Department's: the new ones, whose file nobody there has downloaded yet, apart from those taken. Downloading there marks a
 // design; from /cad it marks nothing, and a design whose file is replaced is new again.
 let {store,wax=false,writable}:{store:WorkspaceStore;wax?:boolean;writable:boolean}=$props();
 interface Stone { shape?: string; size?: string; pieces?: number; caratMilli?: number }
 interface Cad { id: string; code: string; name: string; category?: string; notes?: string; weightMg?: number; stones?: Stone[]; images?: string[]; file?: { name: string; size: number; at: string }; status: string; by: string; createdAt: string; downloadedAt?: string; downloadedBy?: string }
 type List = Reply<Cad[]> & { more?: boolean; waiting?: number };
 let rows=$state<Cad[]>([]);let more=$state(false);let waiting=$state(0);let loading=$state(true);let failed=$state('');
 let status=$state<'new'|'done'>('new');let q=$state('');let busy=$state(false);
 const base=$derived(wax?'/wax':'/cad');
 let asked=0;
 async function load(next=false){const n=++asked;if(!next)failed='';
  try{const p=new URLSearchParams({...(wax?{status}:{}),...(q.trim()?{q:q.trim()}:{}),...(next&&rows.length?{after:rows.at(-1)!.createdAt}:{})});
   const r=await api<List>(`${base}?${p}`);if(n!==asked)return;
   rows=next?[...rows,...r.data]:r.data;more=!!r.more;if(wax&&!next)waiting=r.waiting??0}
  catch(e){if(n===asked)failed=(e as Error).message}finally{if(n===asked)loading=false}}
 // Another tab, the CAD page or the Wax page changed a design: the list reads again. Typing in the search waits a moment.
 $effect(()=>{void store.changes.cad;void store.changes.wax;void status;const wait=q?250:0;const t=setTimeout(()=>untrack(()=>void load()),wait);return()=>clearTimeout(t)});
 async function run(call:()=>Promise<unknown>){busy=true;try{toast.success((await call() as Reply)?.message||'Saved');await load();return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 const stonesText=(d:Cad)=>(d.stones??[]).map(s=>[s.shape,s.size,`× ${s.pieces??0}`,s.caratMilli?`(${s.caratMilli/1000} ct)`:''].filter(Boolean).join(' '));
 const totals=(d:Cad)=>{const pcs=(d.stones??[]).reduce((n,s)=>n+(s.pieces??0),0),ct=(d.stones??[]).reduce((n,s)=>n+(s.caratMilli??0),0);return pcs?`${pcs} stones${ct?` · ${ct/1000} ct`:''}`:''};
 // The file downloads through a link of its own, so the browser shows its progress; the Wax list moves once the API has marked it.
 function download(d:Cad){const a=document.createElement('a');a.href=`/api${base}/${d.id}/file`;a.download=d.file?.name??'';document.body.append(a);a.click();a.remove();if(wax)setTimeout(()=>void load(),1500)}

 // ----- a design's form -----
 const shapes=['Round','Princess','Oval','Cushion','Pear','Marquise','Emerald','Radiant','Asscher','Heart','Baguette','Taper Baguette','Trillion'];
 const types='.3dm,.stl,.obj,.step,.stp,.igs,.iges,.3mf,.ply,.fbx,.3ds,.jcd,.zpr,.ztl,.slc,.cli,.dwg,.dxf,.blend,.zip,.rar,.7z,.pdf';
 type Row={shape:string;size:string;pieces?:number;carat?:number};
 let form=$state<{id:string;name:string;category:string;notes:string;weight?:number;stones:Row[];images:string[]}|null>(null);
 let file=$state<File|null>(null);let percent=$state(-1);let deleting=$state<Cad|null>(null);
 const blank=():Row=>({shape:'Round',size:''});
 function start(d?:Cad){file=null;percent=-1;form={id:d?.id??'',name:d?.name??'',category:d?.category??'',notes:d?.notes??'',weight:d?.weightMg?d.weightMg/1000:undefined,images:[...(d?.images??[])],stones:d?.stones?.length?d.stones.map(s=>({shape:s.shape??'',size:s.size??'',pieces:s.pieces,carat:s.caratMilli?s.caratMilli/1000:undefined})):[blank()]}}
 // Categories used so far (and AnnexOne's own), offered as it is typed.
 let categories=$derived([...new Set([...rows.map(r=>r.category??''),...store.categories])].filter(Boolean));
 async function addPictures(e:Event&{currentTarget:HTMLInputElement}){const input=e.currentTarget,files=[...(input.files??[])];input.value='';const f=form;if(!f)return;busy=true;
  try{for(const p of files.slice(0,12-f.images.length))f.images.push(await store.addImage(p,'cad'))}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function save(e:SubmitEvent){e.preventDefault();const f=form;if(!f)return;
  const details={name:f.name,category:f.category,notes:f.notes,weightMg:Math.round((f.weight||0)*1000),images:f.images,stones:f.stones.filter(s=>s.size.trim()||s.pieces).map(s=>({shape:s.shape,size:s.size,pieces:Math.round(s.pieces||0),caratMilli:Math.round((s.carat||0)*1000)}))};
  if(f.id){if(await run(()=>api(`/cad/${f.id}`,'PATCH',details)))form=null;return}
  if(!file){toast.error('Choose the CAD file');return}
  const body=new FormData();body.set('data',JSON.stringify(details));body.set('file',file);
  percent=0;if(await run(()=>sendFile('/cad',body,n=>percent=n)))form=null;percent=-1}
 // A corrected file in place of the one there.
 async function replace(d:Cad,e:Event&{currentTarget:HTMLInputElement}){const input=e.currentTarget,picked=input.files?.[0];input.value='';if(!picked)return;const body=new FormData();body.set('file',picked);
  const note=toast.loading(`Uploading ${picked.name}…`);await run(()=>sendFile(`/cad/${d.id}/file`,body,n=>{toast.loading(`Uploading ${picked.name} · ${n}%`,{id:note})},'PUT'));toast.dismiss(note)}
 async function remove(){const d=deleting;if(d&&await run(()=>api(`/cad/${d.id}`,'DELETE')))deleting=null}
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-2">
  {#if wax}<Tabs.Root bind:value={status}><Tabs.List><Tabs.Trigger value="new">New{#if waiting}<Badge class="ml-1.5">{waiting}</Badge>{/if}</Tabs.Trigger><Tabs.Trigger value="done">Downloaded</Tabs.Trigger></Tabs.List></Tabs.Root>
  {:else}<p class="label">Every design with its CAD file, pictures and diamonds. New ones show in the Wax Department until their file is downloaded there.</p>{/if}
  <div class="flex w-full gap-2 sm:w-auto"><label class="relative min-w-0 flex-1 sm:w-64"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" placeholder="Name, code or category" aria-label="Search designs" bind:value={q}/></label>
   {#if !wax&&writable}<Button onclick={()=>start()}><Plus data-icon="inline-start"/>New design</Button>{/if}</div>
 </div>
 {#if failed}<div class="grid justify-items-center gap-2 rounded-lg border py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={()=>load()}>Try again</Button></div>
 {:else if loading}<p class="label py-12 text-center">Loading…</p>
 {:else if !rows.length}<div class="grid justify-items-center gap-2 rounded-lg border border-dashed px-4 py-14 text-center"><FileBox class="text-muted-foreground size-8"/><p class="font-medium">{q?'No design matches':wax?status==='new'?'Nothing new to print':'Nothing downloaded yet':'No designs yet'}</p>{#if !q}<p class="label">{wax?'A design uploaded on the CAD page shows here at once.':'Upload a CAD file with its pictures and diamonds.'}</p>{/if}</div>
 {:else}<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">{#each rows as d (d.id)}
  <article class="flex min-w-0 flex-col gap-3 rounded-lg border bg-white p-3">
   {#if d.images?.length}<button type="button" class="relative block overflow-hidden rounded-md border" aria-label={`Pictures of ${d.name}`} onclick={()=>viewImages(d.images!,0,d.name)}><img src={imageSrc(d.images[0],true)} alt="" loading="lazy" decoding="async" class="aspect-[4/3] w-full object-cover"/>{#if d.images.length>1}<Badge variant="secondary" class="absolute right-2 bottom-2">{d.images.length} pictures</Badge>{/if}</button>
   {:else}<div class="bg-muted/50 grid aspect-[4/3] w-full place-items-center rounded-md border"><FileBox class="text-muted-foreground size-8"/></div>{/if}
   <div class="min-w-0"><div class="flex items-start justify-between gap-2"><p class="truncate font-medium" translate="no">{d.name}</p>{#if !wax}<Badge variant={d.status==='new'?'default':'outline'}>{d.status==='new'?'New':'Downloaded'}</Badge>{/if}</div>
    <p class="label truncate">{[d.code,d.category,d.weightMg?grams(d.weightMg):''].filter(Boolean).join(' · ')}</p></div>
   {#if d.stones?.length}<div class="text-sm"><p class="font-medium">{totals(d)}</p><ul class="label">{#each stonesText(d).slice(0,5) as s,i (i)}<li class="truncate">{s}</li>{/each}{#if d.stones.length>5}<li>and {d.stones.length-5} more sizes</li>{/if}</ul></div>{/if}
   {#if d.notes}<p class="line-clamp-3 text-sm whitespace-pre-line">{d.notes}</p>{/if}
   <div class="label mt-auto"><p class="truncate" title={d.file?.name} translate="no">{d.file?.name} · {bytes(d.file?.size??0)}</p><p>By {d.by} · {dateLabel(d.createdAt)}</p>{#if d.downloadedAt}<p>Downloaded by {d.downloadedBy} · {dateLabel(d.downloadedAt)}</p>{/if}</div>
   <div class="flex flex-wrap gap-1.5"><Button size="sm" variant={wax&&status==='new'?'default':'outline'} onclick={()=>download(d)}><Download data-icon="inline-start"/>Download</Button>
    {#if wax&&writable&&d.status!=='new'}<Button size="sm" variant="outline" disabled={busy} onclick={()=>run(()=>api(`/wax/${d.id}/new`,'POST'))}><RotateCcw data-icon="inline-start"/>Back to new</Button>{/if}
    {#if !wax&&writable}<Button size="sm" variant="outline" onclick={()=>start(d)}><Pencil data-icon="inline-start"/>Edit</Button>
     <label class="hover:bg-muted inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border px-2.5 text-sm"><RefreshCw class="size-4"/>New file<input type="file" accept={types} class="sr-only" onchange={e=>replace(d,e)}/></label>
     <Button size="icon-sm" variant="ghost" aria-label={`Delete ${d.name}`} onclick={()=>deleting=d}><Trash2/></Button>{/if}</div>
  </article>{/each}</div>
  {#if more}<Button variant="outline" class="justify-self-center" onclick={()=>load(true)}>Show more</Button>{/if}{/if}
</div>

<Dialog.Root bind:open={()=>!!form,v=>{if(!v&&percent<0)form=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>{form?.id?'Edit design':'New design'}</Dialog.Title><Dialog.Description>{form?.id?'The file stays; New file on the design replaces it.':'One CAD file of up to 200 MB; send several together as a ZIP.'}</Dialog.Description></Dialog.Header>
 {#if form}{@const f=form}<form class="grid gap-4" onsubmit={save}>
  {#if !f.id}<label class="hover:bg-muted/50 grid cursor-pointer justify-items-center gap-1 rounded-lg border border-dashed px-4 py-6 text-center"><FileBox class="text-muted-foreground size-7"/><span class="font-medium break-all">{file?.name??'Choose the CAD file'}</span><span class="label">{file?bytes(file.size):'3DM, STL, OBJ, STEP, IGES, 3MF, DXF… or a ZIP'}</span><input type="file" accept={types} class="sr-only" onchange={e=>{file=e.currentTarget.files?.[0]??null;if(file&&!f.name)f.name=file.name.replace(/\.[^.]*$/,'')}}/></label>{/if}
  <div class="grid gap-4 sm:grid-cols-2"><label class="grid gap-1.5 sm:col-span-2"><span class="label">Name</span><Input bind:value={f.name} required minlength={2} maxlength={120} oninput={title}/></label>
   <label class="grid gap-1.5"><span class="label">Category</span><Input bind:value={f.category} maxlength={60} list="cad-categories" placeholder="Ring, Pendant, Earrings…" oninput={title}/><datalist id="cad-categories">{#each categories as c (c)}<option value={c}></option>{/each}</datalist></label>
   <label class="grid gap-1.5"><span class="label">Finished weight (g, optional)</span><Input type="number" min="0" step="0.001" bind:value={f.weight}/></label></div>
  <fieldset class="grid gap-2"><legend class="label mb-1">Diamonds and stones</legend>
   {#each f.stones as s,i (s)}<div class="grid grid-cols-[1fr_1fr_auto] gap-2 sm:grid-cols-[1.2fr_1.2fr_0.8fr_0.8fr_auto]"><Input aria-label="Shape" list="cad-shapes" placeholder="Shape" maxlength={40} bind:value={s.shape}/><Input aria-label="Size" placeholder="Size: 1.20 mm" maxlength={40} bind:value={s.size}/><Button type="button" variant="ghost" size="icon" class="sm:order-last" aria-label="Remove this stone" onclick={()=>f.stones.splice(i,1)}><X/></Button><Input aria-label="Pieces" type="number" min="1" step="1" placeholder="Pieces" required={!!s.size.trim()} bind:value={s.pieces}/><Input aria-label="Carats" type="number" min="0" step="0.001" placeholder="Carats" bind:value={s.carat}/></div>{/each}
   <datalist id="cad-shapes">{#each shapes as s (s)}<option value={s}></option>{/each}</datalist>
   <Button type="button" variant="outline" size="sm" class="justify-self-start" onclick={()=>f.stones.push(blank())}><Plus data-icon="inline-start"/>Add a size</Button></fieldset>
  <label class="grid gap-1.5"><span class="label">Description</span><Textarea rows={3} maxlength={4000} bind:value={f.notes}/></label>
  <div class="grid gap-1.5"><span class="label">Pictures ({f.images.length} of 12)</span><div class="flex flex-wrap gap-2">{#each f.images as id,i (id)}<div class="relative size-20 overflow-hidden rounded-md border"><img src={imageSrc(id,true)} alt="" class="size-full object-cover"/><button type="button" class="absolute top-0.5 right-0.5 grid size-5 place-items-center rounded-full bg-black/70 text-white" aria-label="Remove this picture" onclick={()=>f.images.splice(i,1)}><X class="size-3"/></button></div>{/each}
   {#if f.images.length<12}<label class="hover:bg-muted grid size-20 cursor-pointer place-items-center rounded-md border border-dashed"><ImagePlus class="text-muted-foreground size-5"/><span class="sr-only">Add pictures</span><input type="file" accept="image/*" multiple class="sr-only" onchange={addPictures}/></label>{/if}</div></div>
  {#if percent>=0}<div class="grid gap-1"><Progress value={percent}/><p class="label">{percent<100?`Uploading · ${percent}%`:'Saving…'}</p></div>{/if}
  <Button type="submit" disabled={busy}>{f.id?'Save design':'Upload design'}</Button>
 </form>{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!deleting,v=>{if(!v)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {deleting?.name}?</Dialog.Title><Dialog.Description>The design leaves the CAD and Wax pages, and its file is removed from the server for good.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>deleting=null}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={remove}>Delete</Button></div></Dialog.Content></Dialog.Root>
