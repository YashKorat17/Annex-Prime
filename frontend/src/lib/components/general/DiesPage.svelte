<script lang="ts">
 import { untrack } from 'svelte';
 import { Download, Eye, FileBox, Package, Pencil, Plus, QrCode, ScanLine, Search, Stamp, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 import DieForm from './DieForm.svelte';
 import DieLabels from './DieLabels.svelte';
 import QrScanner from './QrScanner.svelte';
 import StoragePreview from './StoragePreview.svelte';
 import TableMenu from './TableMenu.svelte';
 import { api, type Reply } from '$lib/api';
 import { designPictures, readDieCode, type Die, type OpenDie } from '$lib/dies';
 import { viewImages } from '$lib/imageview.svelte';
 import { go, pageMemory, route } from '$lib/router.svelte';
 import { heldFor } from '$lib/held';
 import type { MenuList } from '$lib/rowmenu';
 import { designCode, download, readDesignCode, sizeText, stonesTotal, type CadHome, type Counted, type StorageItem } from '$lib/storage';
 import { bytes, grams, imageSrc, qtyLabel, piecesOf, stockTotal } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // /dies (More apps → Dies, backend dies.rs): every die of the company with its photos, code and category. Opening one, or scanning the
 // QR code on it, shows the CAD files it was made from, to see and download by Storage's own rules, and the products it makes.
 // ?die=<code> opens a die (a scan on the Scanner page, a sticker's link), ?from=<design> starts a new one from a CAD design.
 let {store,writable}:{store:WorkspaceStore;writable:boolean}=$props();
 // Come back to, the page stands as it was left, with the dies read last, while it asks for them again.
 type Kept={q:string;category:string;limit:number};
 const memory=pageMemory<Kept>('dies'),was=memory.was,held=untrack(()=>heldFor(store)),last=held.get<{dies:Die[];cats:Counted[]}>('dies');
 let dies=$state.raw<Die[]>(last?.dies??[]);let cats=$state.raw<Counted[]>(last?.cats??[]);
 let loading=$state(!last);let failed=$state('');let busy=$state(false);let limit=$state(was?.limit??60);
 let q=$state(was?.q??'');let category=$state(was?.category??'');
 let shown=$state.raw<OpenDie|null>(null);let form=$state.raw<{die:Die|null;designs:StorageItem[]}|null>(null);
 let labelling=$state.raw<Die[]|null>(null);let deleting=$state.raw<Die|null>(null);let preview=$state.raw<StorageItem|null>(null);let scanning=$state(false);

 let asked=0;
 async function load(){const n=++asked;
  try{const [d,h]=await Promise.all([api<Reply<Die[]>>('/dies'),api<Reply<CadHome>>('/storage/cad')]);
   if(n===asked){dies=d.data??[];cats=h.data.categories;failed='';held.set('dies',{dies,cats})}}
  catch(e){if(n===asked)failed=(e as Error).message}finally{if(n===asked)loading=false}}
 // Another person or tab changed a die, or a CAD design or category: the list reads again, and the die that is open with it.
 $effect(()=>{void store.changes.dies;void store.changes.storage;untrack(()=>{void load();if(shown)void again(shown.die.code)})});
 let listed=untrack(()=>`${q}|${category}`);
 $effect(()=>{const now=`${q}|${category}`;if(now!==listed){listed=now;limit=60}});
 $effect(()=>memory.keep({q,category,limit}));
 async function again(code:string){try{const r=(await api<Reply<OpenDie>>(`/dies/${encodeURIComponent(code)}`)).data;if(shown?.die.code===code)shown=r}catch{/* it was deleted, or its code changed: what is open stays until closed */}}

 // An old sticker holds the ID of a design (CAD-…): the die made from it opens, and with no such die the design itself.
 async function openCode(code:string){scanning=false;
  try{shown=(await api<Reply<OpenDie>>(`/dies/${encodeURIComponent(code)}`)).data}
  catch(e){if((e as {status?:number}).status===404&&readDesignCode(code))go(`/cad?design=${encodeURIComponent(code)}`);else toast.error((e as Error).message)}}
 function scanned(text:string){const code=readDieCode(text)||readDesignCode(text);if(code)void openCode(code);else toast.error('That is not the QR code of a die')}
 async function startFrom(id:string){try{form={die:null,designs:[(await api<Reply<StorageItem>>(`/storage/${encodeURIComponent(id)}`)).data]}}catch(e){toast.error((e as Error).message)}}
 $effect(()=>{const code=(route.query.get('die')??'').trim(),from=route.query.get('from')??'';if(code||from)untrack(()=>{go('/dies',true);if(code)void openCode(code.toUpperCase());else if(writable)void startFrom(from)})});

 let products=$derived(new Map(store.records.filter(r=>r.kind==='products'&&!r.is_delete).map(r=>[r.id,r])));
 let counted=$derived(cats.map(c=>({name:c.name,count:dies.filter(d=>d.category===c.name).length})));
 // Every word typed is looked for in the die's code, name, category and the names and codes of its products.
 let found=$derived.by(()=>{const words=q.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return dies.filter(d=>{if(category&&d.category!==category)return false;if(!words.length)return true;
   const text=`${d.code} ${d.name} ${d.category} ${(d.productIds??[]).map(id=>{const p=products.get(id);return p?`${p.name} ${p.code}`:''}).join(' ')}`.toLowerCase();return words.every(w=>text.includes(w))})});
 let made=$derived((shown?.die.productIds??[]).flatMap(id=>products.get(id)??[]));
 const many=(n:number,one:string)=>`${n} ${n===1?one:`${one}s`}`;
 // The form starts from the die as the server has it, with its designs.
 function edit(){if(shown){form={die:shown.die,designs:shown.designs};shown=null}}
 // From the list the die is read first, as only the open one comes with its designs.
 async function editFrom(d:Die){try{const r=(await api<Reply<OpenDie>>(`/dies/${encodeURIComponent(d.code)}`)).data;form={die:r.die,designs:r.designs}}catch(e){toast.error((e as Error).message)}}
 // A die's right-click menu (a long press on a phone): what its window does.
 const menu=(d:Die):MenuList=>[{label:'Open',icon:Eye,run:()=>openCode(d.code)},writable&&{label:'Edit',icon:Pencil,run:()=>editFrom(d)},{label:'QR code',icon:QrCode,run:()=>labelling=[d]},writable&&{label:'Delete',icon:Trash2,danger:true,separator:true,run:()=>deleting=d}];
 async function saved(d:Die){form=null;await load();await openCode(d.code)}
 async function remove(){const d=deleting;if(!d)return;busy=true;try{toast.success((await api<Reply>(`/dies/${d.id}`,'DELETE')).message);deleting=null;shown=null;await load()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-3 rounded-2xl border bg-white p-4">
  <div class="flex min-w-0 items-center gap-3"><span class="grid size-10 shrink-0 place-items-center rounded-lg bg-black text-white"><Stamp class="size-5"/></span><div class="min-w-0"><h2 class="text-lg font-semibold">Dies</h2><p class="label">{many(dies.length,'die')}</p></div></div>
  <div class="flex flex-wrap gap-2">
   <Button variant="outline" size="sm" onclick={()=>scanning=true}><ScanLine data-icon="inline-start"/>Scan a die</Button>
   {#if found.length}<Button variant="outline" size="sm" title={found.length>500?'The first 500 of them':undefined} onclick={()=>labelling=found.slice(0,500)}><QrCode data-icon="inline-start"/>QR codes</Button>{/if}
   {#if writable}<Button size="sm" onclick={()=>form={die:null,designs:[]}}><Plus data-icon="inline-start"/>Add a die</Button>{/if}
  </div>
 </div>

 <div class="grid gap-2 sm:grid-cols-[1fr_16rem]">
  <label class="relative min-w-0"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" placeholder="Search by name, code or product" aria-label="Search the dies" bind:value={q} onkeydown={e=>{const code=e.key==='Enter'?readDieCode(q)||readDesignCode(q):'';if(code){q='';void openCode(code)}}}/></label>
  <CadCategoryPicker categories={counted} bind:value={category} placeholder="All categories" of={['die','dies']}/>
 </div>

 {#if failed}<div class="grid justify-items-center gap-2 rounded-2xl border py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={()=>void load()}>Try again</Button></div>
 {:else if loading}<div class="grid grid-cols-2 gap-3 lg:grid-cols-4">{#each Array(8) as _,i (i)}<Skeleton class="aspect-square rounded-lg"/>{/each}</div>
 {:else if !found.length}<div class="grid justify-items-center gap-2 rounded-2xl border border-dashed px-4 py-14 text-center"><Stamp class="text-muted-foreground size-8"/><p class="font-medium">{dies.length?'No die matches':'No dies yet'}</p>
  {#if !dies.length}<p class="label max-w-md">Each die gets a code of its own. Link its CAD files and the products it makes, stick its QR code on it, and a scan shows them all.</p>{#if writable}<Button size="sm" class="mt-1" onclick={()=>form={die:null,designs:[]}}><Plus data-icon="inline-start"/>Add a die</Button>{/if}{/if}</div>
 {:else}
  <TableMenu rows={found} {menu} class="grid grid-cols-2 gap-3 lg:grid-cols-4">{#each found.slice(0,limit) as d,i (d.id)}
   <button type="button" data-menu={i} class="hover:border-foreground flex min-w-0 cursor-pointer flex-col overflow-hidden rounded-2xl border bg-white text-left" aria-label={`Open ${d.code} ${d.name}`} onclick={()=>void openCode(d.code)}>
    {#if d.images?.length}<img src={imageSrc(d.images[0],true)} alt="" loading="lazy" decoding="async" class="bg-muted aspect-square w-full object-cover"/>{:else}<span class="bg-muted text-muted-foreground grid aspect-square w-full place-items-center"><Stamp class="size-9"/></span>{/if}
    <span class="grid w-full gap-1 p-2.5"><span class="truncate font-medium" translate="no">{d.name}</span><span class="label truncate" translate="no"><span class="font-mono text-xs">{d.code}</span>{#if d.category} · {d.category}{/if}</span>
     <span class="flex flex-wrap gap-1 empty:hidden">{#if d.designIds?.length}<Badge variant="outline"><FileBox/>{d.designIds.length} CAD</Badge>{/if}{#if d.productIds?.length}<Badge variant="outline"><Package/>{many(d.productIds.length,'product')}</Badge>{/if}</span></span>
   </button>{/each}</TableMenu>
  {#if found.length>limit}<Button variant="outline" class="justify-self-center" onclick={()=>limit+=60}>Show more ({found.length-limit})</Button>{/if}
 {/if}
</div>

{#if shown}{const d=$derived(shown.die)}<Dialog.Root bind:open={()=>true,v=>{if(!v)shown=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title class="break-words" translate="no">{d.name}</Dialog.Title><Dialog.Description translate="no"><span class="font-mono">{d.code}</span>{#if d.category} · {d.category}{/if}</Dialog.Description></Dialog.Header>
 <div class="grid gap-4">
  {#if d.images?.length}<div class="no-scrollbar flex gap-2 overflow-x-auto">{#each d.images as id,i (id)}<button type="button" class="size-32 shrink-0 cursor-zoom-in overflow-hidden rounded-md border" aria-label={`Photo ${i+1} full size`} onclick={()=>viewImages(d.images??[],i,d.name)}><img src={imageSrc(id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/></button>{/each}</div>{/if}
  <section class="grid gap-2" aria-label="CAD files"><h3 class="font-medium">CAD files</h3>
   {#each shown.designs as f (f.id)}{const pic=$derived(designPictures(f)[0])}<div class="flex min-w-0 items-center gap-2.5 rounded-md border p-2">
    {#if pic}<img src={imageSrc(pic,true)} alt="" loading="lazy" decoding="async" class="size-14 shrink-0 rounded object-cover"/>{:else}<span class="bg-muted text-muted-foreground grid size-14 shrink-0 place-items-center rounded"><FileBox class="size-6"/></span>{/if}
    <div class="min-w-0 flex-1"><p class="truncate font-medium" translate="no">{f.name}</p><p class="label truncate text-xs" translate="no">{[designCode(f),f.specs?.weightMg?grams(f.specs.weightMg):'',sizeText(f.specs),stonesTotal(f.specs),bytes(f.size)].filter(Boolean).join(' · ')}</p></div>
    <Button size="icon-sm" variant="ghost" aria-label={`Open ${f.name}`} title="Open" onclick={()=>preview=f}><Eye/></Button>{#if f.canDownload}<Button size="icon-sm" variant="outline" aria-label={`Download ${f.name}`} title="Download" onclick={()=>download(f)}><Download/></Button>{/if}
   </div>{:else}<p class="label text-sm">No CAD file is linked, or none is open to you.</p>{/each}</section>
  {#if made.length}<section class="grid gap-2" aria-label="Products"><h3 class="font-medium">Products made with it</h3><div class="grid gap-2 sm:grid-cols-2">{#each made as p (p.id)}<a href={`/products/${p.id}`} class="hover:bg-muted flex min-w-0 items-center gap-2.5 rounded-md border p-2">
   {#if p.images[0]}<img src={imageSrc(p.images[0],true)} alt="" loading="lazy" decoding="async" class="size-10 shrink-0 rounded object-cover"/>{:else}<span class="bg-muted text-muted-foreground grid size-10 shrink-0 place-items-center rounded"><Package class="size-5"/></span>{/if}
   <span class="min-w-0" translate="no"><span class="block truncate font-medium">{p.name}</span><span class="label block truncate text-xs">{p.code} · {qtyLabel(stockTotal(p),piecesOf(p.stocks))}</span></span></a>{/each}</div></section>{/if}
  <div class="flex flex-wrap justify-end gap-2">{#if writable}<Button variant="ghost" class="text-destructive mr-auto" onclick={()=>deleting=d}><Trash2 data-icon="inline-start"/>Delete</Button>{/if}<Button variant="outline" onclick={()=>{labelling=[d];shown=null}}><QrCode data-icon="inline-start"/>QR code</Button>{#if writable}<Button onclick={edit}><Pencil data-icon="inline-start"/>Edit</Button>{/if}</div>
 </div></Dialog.Content></Dialog.Root>{/if}

{#if preview}<StoragePreview item={preview} business={store.company.name} ontake={download} onfresh={it=>{if(shown)shown={...shown,designs:shown.designs.map(x=>x.id===it.id?it:x)}}} onclose={()=>preview=null}/>{/if}
{#if form}<DieForm {store} die={form.die} designs={form.designs} categories={counted} onclose={()=>form=null} onsaved={d=>void saved(d)}/>{/if}
{#if labelling}<DieLabels dies={labelling} onclose={()=>labelling=null}/>{/if}

<Dialog.Root bind:open={()=>!!deleting,v=>{if(!v)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title class="break-words">Delete <span translate="no">{deleting?.name}</span>?</Dialog.Title><Dialog.Description>The die leaves the list. Its CAD files and products stay, and its code goes to no other die by itself.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>deleting=null}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={()=>void remove()}>Delete</Button></div></Dialog.Content></Dialog.Root>

{#if scanning}<Dialog.Root bind:open={()=>true,v=>{if(!v)scanning=false}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Scan a die</Dialog.Title><Dialog.Description>Point the camera at the QR code on the die. It opens with its CAD files and products.</Dialog.Description></Dialog.Header><QrScanner continuous onscan={scanned}/></Dialog.Content></Dialog.Root>{/if}
