<script lang="ts">
 import { untrack } from 'svelte';
 import { BookImage, CheckCheck, ChevronRight, Download, DraftingCompass, Ellipsis, Eye, FileBox, FileText, Folder, FolderInput, FolderOpen, FolderPlus, Gem, Link as LinkIcon, ListChecks, Lock, Pencil, RefreshCw, RotateCcw, Search, Stamp, Star, Tags, Trash2, Upload, UserRoundCheck, Users, WandSparkles, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import * as Tabs from '$lib/components/ui/tabs';
 import CadCategories from './CadCategories.svelte';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 import CadGive from './CadGive.svelte';
 import CadPeople from './CadPeople.svelte';
 import MoveTo from './MoveTo.svelte';
 import StorageAccess from './StorageAccess.svelte';
 import StorageDetails from './StorageDetails.svelte';
 import StoragePreview from './StoragePreview.svelte';
 import StorageShare from './StorageShare.svelte';
 import TableMenu from './TableMenu.svelte';
 import UploadBar from './UploadBar.svelte';
 import UploadFiles from './UploadFiles.svelte';
 import { api, type Reply } from '$lib/api';
 import { brochurePicks } from '$lib/brochurepicks';
 import { carryTiles, droparea, tilearea, type Dropped } from '$lib/dropfiles';
 import { go, route } from '$lib/router.svelte';
 import type { MenuChoice, MenuList } from '$lib/rowmenu';
 import { designCode, designCost, download, fileUrl, openLinks, readDesignCode, sizeText, stonesTotal, type CadHome, type StorageItem, type StorageList } from '$lib/storage';
 import { bytes, canWrite, dateLabel, grams, imageSrc, money } from '$lib/types';
 import { drawable, undrawn, Uploads, type UploadPlan } from '$lib/uploads.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The CAD Designer: the company's jewellery designs, seen as designs. They are files of Storage, in a folder of its own (/storage shows
 // the same ones), so they count to its space and follow its rules: a folder, a design or a link is for whom it is given to. The stones,
 // weight, size, category and pictures of a design are the file's details. What a person may do comes with each item from the API, which
 // checks it again. Every design has an ID of its own (CAD-…), to find it by. The dies made from the designs are the Dies page's, with their
 // own codes and QR stickers (DiesPage.svelte): a new die starts from a design here. Several designs can be ticked at once, to give
 // people access to them, sort them, move them or delete them: with Select, or with Ctrl or Shift and a click as in a computer's own
 // folders. What is on the page is dragged onto a folder, or onto the way up to it, to move it there; files and folders from the computer
 // can be dropped anywhere on the page, or on a folder in it. The browser draws the pictures of a 3D file as it goes up
 // (uploads.svelte.ts), and the dies show those same pictures.
 let {store}:{store:WorkspaceStore}=$props();
 let home=$state<CadHome>({folderId:'',designs:0,categories:[],canEdit:false,canManage:false,canTeam:false});
 // The folder being looked at ('' the CAD Designer's own), and what is searched for in all of them.
 let folder=$state('');let q=$state('');let category=$state('');let taken=$state<''|'done'>('');
 let data=$state<StorageList>({items:[],breadcrumbs:[],usedBytes:0,limitBytes:200<<20,unlimited:false,categories:[],waiting:0,canAdd:false,canManage:false});
 let loading=$state(true);let failed=$state('');let busy=$state(false);let limit=$state(60);
 let folderOpen=$state(false);let folderName=$state('');let renaming=$state<StorageItem|null>(null);let renameText=$state('');let deleting=$state<StorageItem|null>(null);
 let detailing=$state<StorageItem|'new'|null>(null);let allowing=$state<StorageItem|null>(null);let sharing=$state<StorageItem|null>(null);let preview=$state<StorageItem|null>(null);
 let sorting=$state(false);let people=$state.raw<{all:StorageItem[];home?:StorageItem}|null>(null);let moving=$state.raw<StorageItem[]|null>(null);
 let replaceInput=$state<HTMLInputElement|null>(null);let replacing:StorageItem|null=null;
 const uploads=new Uploads();
 let anywhere=$derived(!!(q.trim()||category||taken));
 // Where a new design or folder goes: the folder open now; while searching, the CAD Designer's own.
 let here=$derived(!anywhere&&folder?folder:home.folderId);
 let mayAdd=$derived(anywhere||!folder?home.canEdit:data.canAdd);
 // The way from the CAD Designer's folder down to this one; and this folder itself, for the owner to say who sees it.
 let trail=$derived.by(()=>{const at=data.breadcrumbs.findIndex(b=>b.cad);return data.breadcrumbs.slice(at+1)});
 let current=$derived(anywhere?undefined:data.breadcrumbs.at(-1));
 let folders=$derived(data.items.filter(i=>i.type==='folder'));let designs=$derived(data.items.filter(i=>i.type==='file'));

 // ----- the list -----
 let asked=0;
 async function load(){const n=++asked;
  const p=new URLSearchParams({parent:folder||'cad',within:'cad',...(q.trim()?{q:q.trim()}:{}),...(category?{category}:{}),...(taken?{state:taken}:{})});
  try{
   const [h,r]=await Promise.all([api<Reply<CadHome>>('/storage/cad'),api<Reply<StorageList>>(`/storage?${p}`)]);
   if(n===asked){home=h.data;data=r.data;failed='';
    // What is ticked goes on with what the server says of it now.
    if(picked.size){const m=new Map(picked);for(const i of r.data.items)if(m.has(i.id))m.set(i.id,i);picked=m}}
  }catch(e){if(n!==asked)return;
   // The folder went away, or was closed to this person: back to the top.
   if(folder&&(e as {status?:number}).status===404){folder='';return}
   failed=(e as Error).message}
  finally{if(n===asked)loading=false}}
 // Another person or tab changed a design: the list reads again. Typing in the search waits a moment.
 $effect(()=>{void store.changes.storage;void folder;void category;void taken;const t=setTimeout(()=>untrack(()=>void load()),q?250:0);return()=>clearTimeout(t)});
 $effect(()=>{void folder;void category;void taken;void q;limit=60});
 function openFolder(id:string){q='';category='';taken='';folder=id}
 async function run(call:()=>Promise<unknown>){busy=true;try{const r=await call() as Reply;toast.success(r?.message||'Saved');await load();return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 async function makeFolder(e:SubmitEvent){e.preventDefault();if(await run(()=>api('/storage/folders','POST',{parentId:here,name:folderName.trim()}))){folderName='';folderOpen=false}}
 async function saveRename(e:SubmitEvent){e.preventDefault();const r=renaming;if(r&&await run(()=>api(`/storage/${r.id}`,'PATCH',{name:renameText.trim()})))renaming=null}
 async function remove(){const d=deleting;if(d&&await run(()=>api(`/storage/${d.id}`,'DELETE')))deleting=null}
 async function sheet(item:StorageItem){try{const {exportDesignPDF}=await import('$lib/designpdf');await exportDesignPDF(item,store.company.name)}catch(e){toast.error((e as Error).message)}}
 // A design is marked downloaded once somebody who only downloads has it: the list says so a moment later.
 function take(item:StorageItem){download(item);if(item.oneTime||item.specs)setTimeout(()=>void load(),1500)}
 // Everything in the CAD Designer's own folder, and that folder, with who is named on each, whatever is open or searched for now.
 async function openPeople(){busy=true;try{const r=(await api<Reply<StorageList>>('/storage?parent=cad&within=cad&state=all')).data;people={all:r.items,home:r.breadcrumbs.at(-1)}}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 // sending: the files dropped or chosen and the folder they were dropped on, for the upload window to ask the rest.
 let sending=$state.raw<{files:Dropped[];folder:string}|null>(null);let over=$state(false);let overFolder=$state('');
 let homeClosed=$derived(!!data.breadcrumbs.find(b=>b.cad)?.private);
 const drop=(files:Dropped[],to=here)=>{if(!uploads.now&&!sending&&!detailing)sending={files,folder:to}};
 // The files go up while the page can be used, then the page goes to where they are and their pictures are drawn.
 async function upload(plan:UploadPlan){sending=null;const {good,folder:to}=await uploads.carry(plan,data);if(!good.length){void load();return}
  goTo(to);if(await uploads.draw(store,good))void load()}
 function goTo(id:string){const want=id===home.folderId?'':id;if(anywhere||want!==folder)openFolder(want);void load()}
 async function replaceFile(e:Event&{currentTarget:HTMLInputElement}){const files=[...(e.currentTarget.files??[])],on=replacing;e.currentTarget.value='';replacing=null;
  if(!files.length||!on)return;busy=true;const good=await uploads.send(files,{replace:on.id},data);busy=false;await load();if(await uploads.draw(store,good))void load()}
 // Designs without a picture, those from before pictures drew themselves among them: drawn when asked, as each file is read again.
 let bare=$derived(designs.filter(undrawn));
 // Drawing one that has pictures already adds the new ones after them.
 async function drawThese(list:StorageItem[]){if(await uploads.draw(store,list.filter(drawable).map(item=>({item}))))void load()}
 // ----- several at once -----
 const most=500;
 let picking=$state(false);let picked=$state.raw<Map<string,StorageItem>>(new Map());
 let giving=$state.raw<StorageItem[]|null>(null);let clearing=$state(false);let into=$state('');
 let mayDies=$derived(canWrite(store.user?.role??'','dies'));
 let chosen=$derived([...picked.values()]);let chosenDesigns=$derived(chosen.filter(i=>i.type==='file'));
 let mayChange=$derived(!!chosen.length&&chosen.every(i=>i.canChange));let takeable=$derived(chosenDesigns.filter(i=>i.canDownload));
 let allShown=$derived(data.items.length>0&&data.items.every(i=>picked.has(i.id)));
 function pick(item:StorageItem){const m=new Map(picked);if(!m.delete(item.id)){if(m.size>=most){toast.error(`Choose up to ${most} at a time`);return}m.set(item.id,item)}picked=m}
 // The tiles in the order they are seen, for a range of them and for the right-click menu.
 let order=$derived([...folders,...designs.slice(0,limit)]);let last='';
 const open=(item:StorageItem)=>{if(item.type==='folder')openFolder(item.id);else preview=item};
 // A click opens a tile, or ticks it while ticking. With Ctrl (⌘) it ticks at any time, with Shift every tile from the last one ticked.
 function tap(e:MouseEvent,item:StorageItem){
  const add=e.ctrlKey||e.metaKey,at=order.findIndex(i=>i.id===item.id),from=e.shiftKey?order.findIndex(i=>i.id===last):-1;
  if(!add&&!e.shiftKey&&(!picking||item.type==='folder')){open(item);return}
  picking=true;last=item.id;
  if(from<0){pick(item);return}
  const m=new Map(picked);for(const i of order.slice(Math.min(from,at),Math.max(from,at)+1))if(m.size<most)m.set(i.id,i);picked=m}
 function pickAll(){const m=new Map(picked);for(const i of data.items){if(allShown)m.delete(i.id);else if(m.size<most)m.set(i.id,i)}picked=m}
 function stopPicking(){picking=false;picked=new Map();last=''}
 // One request for each, four at a time: one that is refused says why, and the rest go on. When deleting, what is gone already (a design
 // in a folder deleted with it) counts as done.
 async function each(list:StorageItem[],call:(i:StorageItem)=>Promise<unknown>,did:(n:number)=>string,deletes=false){busy=true;let n=0,why='';const left=[...list],done=new Set<string>();
  await Promise.all(Array.from({length:4},async()=>{for(let i=left.shift();i;i=left.shift()){try{await call(i);n++;done.add(i.id)}catch(e){if(deletes&&(e as {status?:number}).status===404){n++;done.add(i.id)}else why=(e as Error).message}}}));
  busy=false;if(n)toast.success(did(n));if(why)toast.error(`${list.length-n} of ${list.length} could not: ${why}`);return done}
 const many=(n:number,one='design')=>`${n} ${n===1?one:`${one}s`}`;
 async function sortInto(name:string){await each(chosenDesigns,i=>api(`/storage/${i.id}`,'PATCH',{specs:{...i.specs,category:name}}),n=>`${many(n)} in ${name}`);await load()}
 async function removeAll(){const gone=await each(chosen,i=>api(`/storage/${i.id}`,'DELETE'),n=>`${many(n,'item')} deleted`,true);clearing=false;picked=new Map([...picked].filter(([id])=>!gone.has(id)));await load()}
 // ----- moving -----
 // dragged: what is being dragged on the page: the tile taken hold of, or all that is ticked when it is one of those. A finger drags the
 // page itself, so on a phone "Move to a folder" does it.
 let dragged=$state.raw<StorageItem[]>([]);const mouse=matchMedia('(pointer: fine)').matches;
 function lift(e:DragEvent,item:StorageItem){dragged=picked.has(item.id)?chosen.filter(i=>i.canChange):[item];carryTiles(e,dragged.length>1?many(dragged.length,'item'):item.name)}
 const lands=(to:string,mayAdd:boolean)=>mayAdd&&!!to&&!dragged.some(i=>i.id===to)&&dragged.some(i=>(i.parentId??'')!==to);
 async function move(list:StorageItem[],to:string){dragged=[];moving=null;const going=list.filter(i=>i.canChange&&i.id!==to&&(i.parentId??'')!==to);if(!going.length||busy)return;
  const gone=await each(going,i=>api(`/storage/${i.id}`,'PATCH',{parentId:to}),n=>`${many(n,'item')} moved`);picked=new Map([...picked].filter(([id])=>!gone.has(id)));await load()}
 const hold=(id:string)=>(on:boolean)=>{if(on)overFolder=id;else if(overFolder===id)overFolder=''};

 // Browsers start downloads one by one, so there is a moment between them.
 async function takeAll(){const list=takeable.slice(0,20);busy=true;for(const i of list){download(i);await new Promise(done=>setTimeout(done,700))}busy=false;setTimeout(()=>void load(),1500)}
 function toBrochure(){brochurePicks.designs=chosenDesigns.map(i=>i.id);go('/pdf-maker?from=cad')}

 // ----- what can be done with one -----
 // A tile's "…" menu and its right-click menu (a long press on a phone) hold the same choices. Right-clicking one of several that are
 // ticked offers what the bar above does with all of them.
 function actions(item:StorageItem):MenuList{const file=item.type==='file',mine=!!item.canChange;return [
  {label:'Open',icon:file?Eye:FolderOpen,run:()=>open(item)},
  file&&item.canDownload&&{label:item.oneTime?'Download once':'Download',icon:Download,run:()=>take(item)},
  {label:picked.has(item.id)?'Untick':'Select',icon:ListChecks,run:()=>{picking=true;last=item.id;pick(item)}},
  file&&mine&&{label:'Stones and details',icon:Gem,run:()=>detailing=item,separator:true},
  file&&mine&&(item.specs?.images?.length??0)>1&&{label:'Choose the main picture',icon:Star,run:()=>preview=item},
  drawable(item)&&{label:'Draw 4 pictures',icon:WandSparkles,run:()=>drawThese([item])},
  file&&mayDies&&{label:'New die from it',icon:Stamp,run:()=>go(`/dies?from=${item.id}`)},
  !!item.specs&&{label:'PDF of the design',icon:FileText,run:()=>sheet(item)},
  home.canManage&&{label:'Who can see it',icon:UserRoundCheck,run:()=>allowing=item,separator:true},
  mine&&item.canDownload&&!item.oneTime&&{label:'Links for a time or once',icon:LinkIcon,run:()=>sharing=item},
  mine&&{label:'Move to a folder',icon:FolderInput,run:()=>moving=[item]},
  file&&mine&&{label:'Put a new file in its place',icon:RefreshCw,run:()=>{replacing=item;replaceInput?.click()}},
  mine&&!!item.specs&&!!item.downloadedAt&&{label:'Take off “Downloaded”',icon:RotateCcw,run:()=>run(()=>api(`/storage/${item.id}`,'PATCH',{fresh:true}))},
  mine&&{label:'Rename',icon:Pencil,run:()=>{renaming=item;renameText=item.name}},
  mine&&{label:'Delete',icon:Trash2,danger:true,separator:true,run:()=>deleting=item}]}
 const together=():MenuList=>[
  home.canManage&&{label:`Give access to ${many(chosen.length,'item')}`,icon:UserRoundCheck,run:()=>giving=chosen},
  mayChange&&{label:`Move ${many(chosen.length,'item')} to a folder`,icon:FolderInput,run:()=>moving=chosen},
  chosenDesigns.some(drawable)&&{label:'Draw 4 pictures of each',icon:WandSparkles,run:()=>drawThese(chosenDesigns)},
  !!takeable.length&&{label:'Download',icon:Download,run:takeAll},
  !!chosenDesigns.length&&{label:'PDF brochure',icon:BookImage,run:toBrochure},
  {label:'Untick all',icon:X,run:stopPicking,separator:true},
  mayChange&&{label:`Delete ${many(chosen.length,'item')}`,icon:Trash2,danger:true,run:()=>clearing=true}];
 const menu=(item:StorageItem)=>picked.has(item.id)&&chosen.length>1?together():actions(item);

 // ----- what they cost -----
 // A design costs its finished weight at its category's price a gram (Categories); one without either is not in the total.
 const costOf=(list:StorageItem[])=>list.reduce((n,i)=>n+designCost(i,home.categories),0);const weightOf=(list:StorageItem[])=>list.reduce((n,i)=>n+(i.specs?.weightMg??0),0);
 let shownCost=$derived(costOf(designs));let priced=$derived(designs.filter(i=>designCost(i,home.categories)).length);

 // ----- finding a design by its ID -----
 async function openCode(code:string){
  try{const p=new URLSearchParams({parent:'cad',within:'cad',q:code}),hit=(await api<Reply<StorageList>>(`/storage?${p}`)).data.items.find(i=>i.type==='file'&&designCode(i)===code);
   if(hit)preview=hit;else toast.error(`No design with the ID ${code} is open to you`)}catch(e){toast.error((e as Error).message)}}
 // Stickers printed for dies before v1.98 hold the design's ID: one that no die is linked to comes here as /cad?design=CAD-…
 $effect(()=>{const code=readDesignCode(route.query.get('design')??'');if(code)untrack(()=>{go('/cad',true);void openCode(code)})});

 const kind=(name:string)=>{const at=name.lastIndexOf('.');return at>0&&name.length-at<=6?name.slice(at+1).toUpperCase():'FILE'};
 const picture=(i:StorageItem)=>i.specs?.images?.length?imageSrc(i.specs.images[0],true):i.mime?.startsWith('image/')&&i.hasThumb&&i.canDownload&&!i.oneTime?fileUrl(i,{inline:true,quality:'low'}):'';
 const heads=(n:number)=>`${n} ${n===1?'person':'people'}`;
</script>

{#snippet marks(item:StorageItem)}{#if item.private}<Badge variant="outline"><Lock/>Private</Badge>{/if}{#if openLinks(item)}<Badge variant="outline"><LinkIcon/>{openLinks(item)}</Badge>{/if}{#if item.access?.length}<Badge variant="outline"><Users/>{heads(item.access.length)}</Badge>{/if}{#if item.oneTime}<Badge variant="secondary">Download once</Badge>{/if}{/snippet}

{#snippet more(item:StorageItem,style:string)}<DropdownMenu.Root>
 <DropdownMenu.Trigger class={`grid size-8 shrink-0 place-items-center rounded-md pointer-coarse:size-10 ${style}`} aria-label={`More for ${item.name}`}><Ellipsis class="size-4"/></DropdownMenu.Trigger>
 <DropdownMenu.Content align="end" class="min-w-52">{#each actions(item).filter((c):c is MenuChoice=>!!c) as c,i (i)}{#if c.separator&&i}<DropdownMenu.Separator/>{/if}<DropdownMenu.Item class="justify-start" variant={c.danger?'destructive':'default'} onSelect={()=>void c.run?.()}>{#if c.icon}<c.icon/>{/if}{c.label}</DropdownMenu.Item>{/each}</DropdownMenu.Content>
</DropdownMenu.Root>{/snippet}

<div class="relative grid gap-4" {@attach droparea(files=>{if(mayAdd)drop(files)},on=>over=on&&mayAdd)}>
 {#if over}<div class="border-foreground pointer-events-none fixed inset-4 z-40 grid place-items-center rounded-xl border-2 border-dashed bg-white/85"><p class="flex items-center gap-2 text-lg font-medium"><Upload class="size-6"/>Drop to upload{#if trail.length&&!anywhere} into <span translate="no">{trail.at(-1)?.name}</span>{/if}</p></div>{/if}
 <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border bg-white p-4">
  <div class="flex min-w-0 items-center gap-3"><span class="grid size-10 shrink-0 place-items-center rounded-lg bg-black text-white"><DraftingCompass class="size-5"/></span><div class="min-w-0"><h2 class="text-lg font-semibold">CAD Designer</h2><p class="label">{[`${home.designs} ${home.designs===1?'design':'designs'}`,`${bytes(data.usedBytes)} of ${data.unlimited?'unlimited':bytes(data.limitBytes)} Storage used`].filter(Boolean).join(' · ')}</p></div></div>
  <div class="flex flex-wrap gap-2">
   {#if home.designs}<Button variant="outline" size="sm" href="/pdf-maker?from=cad"><BookImage data-icon="inline-start"/>PDF brochure</Button>{/if}
   {#if home.canTeam}<Button variant="outline" size="sm" disabled={busy} onclick={openPeople}><Users data-icon="inline-start"/>People</Button>{/if}
   {#if home.canEdit}<Button variant="outline" size="sm" onclick={()=>sorting=true}><Tags data-icon="inline-start"/>Categories</Button>{/if}
   {#if mayAdd}<Button variant="outline" size="sm" disabled={busy} onclick={()=>{folderName='';folderOpen=true}}><FolderPlus data-icon="inline-start"/>New folder</Button>
    <Button variant="outline" size="sm" disabled={busy} onclick={()=>drop([])}><Upload data-icon="inline-start"/>Upload files</Button>
    <Button size="sm" disabled={busy} onclick={()=>detailing='new'}><Gem data-icon="inline-start"/>Upload a design</Button>{/if}
  </div>
  <input bind:this={replaceInput} type="file" class="hidden" aria-hidden="true" tabindex="-1" onchange={replaceFile}/>
 </div>

 <UploadBar {uploads} canManage={home.canManage} onchanged={()=>void load()}/>

 <div class="grid gap-2">
  <div class="flex flex-wrap items-center gap-2">
   <label class="relative min-w-0 flex-1 basis-56"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" placeholder="Search by name, ID, category or stone" aria-label="Search the designs" bind:value={q} onkeydown={e=>{const code=e.key==='Enter'?readDesignCode(q):'';if(code){q='';void openCode(code)}}}/></label>
   {#if home.categories.length}<div class="min-w-0 flex-1 basis-48 sm:max-w-64"><CadCategoryPicker categories={home.canEdit?home.categories:home.categories.filter(c=>c.count)} bind:value={category} placeholder="All categories"/></div>{/if}
   <Tabs.Root bind:value={taken}><Tabs.List><Tabs.Trigger value="">All</Tabs.Trigger><Tabs.Trigger value="done">Downloaded</Tabs.Trigger></Tabs.List></Tabs.Root>
   {#if data.items.length||picking}<Button variant={picking?'default':'outline'} aria-pressed={picking} onclick={()=>picking?stopPicking():picking=true}><ListChecks data-icon="inline-start"/>{picking?'Done':'Select'}</Button>{/if}
  </div>
 </div>

 {#if anywhere||trail.length||(current&&home.canManage)}<div class="flex min-w-0 flex-wrap items-center gap-1 text-sm">
  {#if anywhere}<span class="label">Looking in every folder</span><Button variant="ghost" size="sm" onclick={()=>openFolder(folder)}>Show the folders</Button>
  {:else}
   <Button {@attach tilearea(()=>lands(home.folderId,home.canEdit),()=>void move(dragged,home.folderId),hold(home.folderId))} variant="ghost" size="sm" class={overFolder&&overFolder===home.folderId?'ring-foreground ring-1':''} onclick={()=>openFolder('')}>All designs</Button>
   {#each trail as b (b.id)}<ChevronRight class="text-muted-foreground size-4 shrink-0"/><Button {@attach tilearea(()=>lands(b.id,!!b.canChange),()=>void move(dragged,b.id),hold(b.id))} variant="ghost" size="sm" class={['max-w-48',overFolder===b.id&&'ring-foreground ring-1']} onclick={()=>openFolder(b.id)}><span class="truncate" translate="no">{b.name}</span></Button>{/each}
   {#if current&&home.canManage}<span class="ml-auto flex flex-wrap items-center gap-1.5">{@render marks(current)}<Button variant="outline" size="sm" onclick={()=>allowing=current??null}><UserRoundCheck data-icon="inline-start"/>Who can see {trail.length?'this folder':'all designs'}</Button></span>{/if}
  {/if}
 </div>{/if}

 {#if shownCost&&!picking}<p class="flex flex-wrap items-baseline gap-x-2 text-sm"><span class="label">Total cost{category?'':' of the designs shown'}{#if category} of <span translate="no">{category}</span>{/if}</span><span class="font-semibold tabular-nums">{money(shownCost)}</span><span class="label">{grams(weightOf(designs))}{priced<designs.length?` · ${designs.length-priced} without a weight or a price`:''}</span></p>{/if}

 {#if bare.length&&!picking&&!uploads.drawing}<div class="flex flex-wrap items-center gap-x-3 gap-y-1.5 text-sm"><span class="label">{bare.length} {bare.length===1?'CAD file has':'CAD files have'} no picture</span><Button size="sm" variant="outline" onclick={()=>void drawThese(bare)}><WandSparkles data-icon="inline-start"/>{bare.length===1?'Draw it':'Draw them'}</Button></div>{/if}

 {#if picking}<div class="sticky top-[calc(var(--header-h,3.5rem)+0.5rem)] z-10 grid gap-2 rounded-lg border bg-white p-2.5 shadow-md">
  <div class="flex flex-wrap items-center gap-x-3 gap-y-1"><span class="font-medium tabular-nums">{chosen.length} selected</span>{#if weightOf(chosenDesigns)}<span class="label text-sm tabular-nums">{grams(weightOf(chosenDesigns))}</span>{/if}{#if costOf(chosenDesigns)}<span class="text-sm font-semibold tabular-nums">{money(costOf(chosenDesigns))}</span>{/if}
   <Button size="sm" variant="ghost" class="ml-auto" disabled={!data.items.length} onclick={pickAll}><CheckCheck data-icon="inline-start"/>{allShown?'Untick all':'Tick all'}</Button><Button size="icon-sm" variant="ghost" aria-label="Stop selecting" onclick={stopPicking}><X/></Button></div>
  <div class="no-scrollbar -mx-1 flex gap-1.5 overflow-x-auto px-1 pb-0.5 *:shrink-0">
   {#if home.canManage}<Button size="sm" disabled={busy||!chosen.length} onclick={()=>giving=chosen}><UserRoundCheck data-icon="inline-start"/>Give access</Button>{/if}
   {#if home.canEdit&&home.categories.length&&chosenDesigns.length&&mayChange}<div class="w-52"><CadCategoryPicker categories={home.categories} bind:value={into} label="Put them in a category" placeholder="Put in a category…" onchange={name=>{queueMicrotask(()=>into='');if(name)void sortInto(name)}}/></div>{/if}
   <Button size="sm" variant="outline" disabled={busy||!mayChange} onclick={()=>moving=chosen}><FolderInput data-icon="inline-start"/>Move to a folder</Button>
   {#if chosenDesigns.some(drawable)}<Button size="sm" variant="outline" disabled={busy} title="Four pictures of each, from four angles" onclick={()=>void drawThese(chosenDesigns)}><WandSparkles data-icon="inline-start"/>Draw pictures</Button>{/if}
   <Button size="sm" variant="outline" disabled={busy||!chosenDesigns.length} onclick={toBrochure}><BookImage data-icon="inline-start"/>PDF brochure</Button>
   <Button size="sm" variant="outline" disabled={busy||!takeable.length} title={takeable.length>20?'The first 20 of them':undefined} onclick={()=>void takeAll()}><Download data-icon="inline-start"/>Download{takeable.length>20?' 20':''}</Button>
   <Button size="sm" variant="outline" disabled={busy||!mayChange} onclick={()=>clearing=true}><Trash2 data-icon="inline-start"/>Delete</Button>
  </div>
 </div>{/if}

 {#if failed}<div class="grid justify-items-center gap-2 rounded-lg border py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={()=>void load()}>Try again</Button></div>
 {:else if loading}<div class="grid grid-cols-2 gap-3 lg:grid-cols-4">{#each Array(8) as _,i (i)}<Skeleton class="aspect-square rounded-lg"/>{/each}</div>
 {:else if !data.items.length}
  <div class="grid justify-items-center gap-2 rounded-lg border border-dashed px-4 py-14 text-center"><DraftingCompass class="text-muted-foreground size-8"/>
   <p class="font-medium">{anywhere?'No design matches':folder?'This folder is empty':mayAdd?'No designs yet':'No designs are open to you yet'}</p>
   {#if !anywhere}<p class="label max-w-md">{mayAdd?'Drop your 3DM, STL, STEP or any other files here, or whole folders of them. Folders keep the designs of a customer or a collection together, each open to whom you choose.':'Ask the owner to give you a folder or a design. Other files given to you are in Storage.'}</p>{/if}
   {#if !anywhere&&mayAdd}<Button size="sm" class="mt-1" onclick={()=>detailing='new'}><Gem data-icon="inline-start"/>Upload a design</Button>{:else if !anywhere&&!folder}<Button size="sm" variant="outline" class="mt-1" href="/storage">Open Storage</Button>{/if}</div>
 {:else}
  <!-- Shift with a click ticks a range; without this the browser would mark the words between as text. -->
  <TableMenu rows={order} {menu}><div class="grid gap-4" role="presentation" onmousedown={e=>{if(e.shiftKey)e.preventDefault()}} ondragend={()=>{dragged=[];overFolder=''}}>
  {#if folders.length}<div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">{#each folders as f,n (f.id)}<div data-menu={n} role="group" aria-label={f.name} draggable={mouse&&!!f.canChange} ondragstart={e=>lift(e,f)} {@attach droparea(files=>{if(f.canChange)drop(files,f.id)},on=>hold(f.id)(on&&!!f.canChange))} {@attach tilearea(()=>lands(f.id,!!f.canChange),()=>void move(dragged,f.id),hold(f.id))} class={['flex min-w-0 items-center gap-1 rounded-lg border bg-white pr-1.5',(picked.has(f.id)||overFolder===f.id)&&'border-foreground ring-1 ring-foreground']}>
   {#if picking}<label class="grid min-h-14 shrink-0 cursor-pointer place-items-center pl-3"><Checkbox checked={picked.has(f.id)} onCheckedChange={()=>pick(f)} aria-label={`Select ${f.name}`}/></label>{/if}
   <button type="button" class="hover:bg-muted flex min-h-14 min-w-0 flex-1 items-center gap-2.5 rounded-l-lg px-3 py-2 text-left" onclick={e=>tap(e,f)}><Folder class="size-5 shrink-0"/><span class="min-w-0"><span class="block truncate font-medium" translate="no">{f.name}</span><span class="mt-0.5 flex flex-wrap gap-1 empty:hidden">{@render marks(f)}</span></span></button>{#if !picking}{@render more(f,'hover:bg-muted')}{/if}</div>{/each}</div>{/if}
  {#if designs.length}<div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
   {#each designs.slice(0,limit) as item,n (item.id)}{const s=$derived(item.specs)}{const pic=$derived(picture(item))}{const cost=$derived(designCost(item,home.categories))}{const on=$derived(picked.has(item.id))}
    <article data-menu={folders.length+n} draggable={mouse&&!!item.canChange} ondragstart={e=>lift(e,item)} class={['flex min-w-0 flex-col overflow-hidden rounded-lg border bg-white',on&&'border-foreground ring-1 ring-foreground']}>
     <div class="relative">
      <button type="button" class="block w-full cursor-pointer" aria-label={picking?`${on?'Untick':'Tick'} ${item.name}`:`Open ${item.name}`} aria-pressed={picking?on:undefined} onclick={e=>tap(e,item)}>{#if pic}<img src={pic} alt="" draggable={false} loading="lazy" decoding="async" class="aspect-square w-full bg-muted object-cover"/>{:else}<span class="grid aspect-square w-full place-content-center justify-items-center gap-1.5 bg-muted text-muted-foreground"><FileBox class="size-9"/><span class="text-xs font-medium" translate="no">{kind(item.name)}</span></span>{/if}</button>
      <div class="pointer-events-none absolute top-2 left-2 flex flex-wrap gap-1">{#if item.downloadedAt}<Badge variant="secondary" title={`${item.downloadedBy} · ${dateLabel(item.downloadedAt)}`}>Downloaded</Badge>{/if}</div>
      {#if picking}<span class="pointer-events-none absolute top-2 right-2 grid place-items-center rounded bg-white p-0.5 shadow-sm"><Checkbox checked={on} tabindex={-1} aria-hidden="true"/></span>{:else}<div class="absolute top-1.5 right-1.5">{@render more(item,'bg-white/90 text-black shadow-sm hover:bg-white')}</div>{/if}
     </div>
     <div class="flex min-w-0 flex-1 flex-col gap-1 p-2.5">
      <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" title={item.name} translate="no" onclick={e=>tap(e,item)}>{item.name}</button>
      <p class="label truncate" translate="no"><span class="font-mono text-xs">{designCode(item)}</span>{#if s?.category} · {s.category}{/if}</p>
      {#if s?.stones?.length}<p class="flex min-w-0 items-center gap-1 text-sm"><Gem class="size-3.5 shrink-0"/><span class="truncate">{stonesTotal(s)}</span></p>{/if}
      {#if s?.weightMg||sizeText(s)}<p class="label truncate">{[s?.weightMg?grams(s.weightMg):'',sizeText(s)].filter(Boolean).join(' · ')}</p>{/if}
      {#if cost}<p class="truncate text-sm font-medium tabular-nums" title="Its weight at the category's price a gram">{money(cost)}</p>{/if}
      <div class="flex flex-wrap gap-1 empty:hidden">{@render marks(item)}</div>
      <div class="mt-auto flex gap-1.5"><Button variant="outline" size="sm" class="min-w-0 flex-1" onclick={()=>preview=item}><Eye data-icon="inline-start"/>View</Button>{#if item.canDownload}<Button variant="outline" size="sm" class="min-w-0 sm:flex-1" aria-label={`Download ${item.name}`} title={bytes(item.size)} onclick={()=>take(item)}><Download data-icon="inline-start"/><span class="hidden sm:inline">Download</span></Button>{/if}</div>
     </div>
    </article>{/each}
  </div>
  {#if designs.length>limit}<Button variant="outline" class="justify-self-center" onclick={()=>limit+=60}>Show more ({designs.length-limit})</Button>{/if}{/if}
  </div></TableMenu>
 {/if}
</div>

{#if detailing}<StorageDetails {store} cad item={detailing==='new'?null:detailing} parentId={here} home={home.folderId} {homeClosed} boss={home.canManage} {category} categories={home.categories} onclose={()=>detailing=null} onsaved={to=>{if(to===undefined)void load();else goTo(to)}}/>{/if}
{#if sending}<UploadFiles cad files={sending.files} folder={sending.folder} home={home.folderId} {homeClosed} boss={home.canManage} categories={home.categories} {category} onclose={()=>sending=null} onsend={plan=>void upload(plan)}/>{/if}
{#if allowing}<StorageAccess item={allowing} onclose={()=>allowing=null} onsaved={()=>void load()}/>{/if}
{#if sharing}<StorageShare item={sharing} onclose={()=>sharing=null} onsaved={()=>void load()}/>{/if}
{#if preview}<StoragePreview item={preview} business={store.company.name} ontake={take} onfresh={it=>data={...data,items:data.items.map(x=>x.id===it.id?it:x)}} onclose={()=>preview=null}/>{/if}
{#if giving}<CadGive items={giving} onclose={()=>giving=null} onsaved={()=>void load()}/>{/if}
{#if sorting}<CadCategories categories={home.categories} onclose={()=>sorting=false} onsaved={list=>{home.categories=list;if(category&&!list.some(c=>c.name===category))category='';void load()}}/>{/if}
{#if moving}<MoveTo items={moving} home={home.canEdit?home.folderId:''} {homeClosed} onclose={()=>moving=null} onmove={to=>void move(moving??[],to)}/>{/if}
{#if people}<CadPeople {store} all={people.all} home={people.home} canManage={home.canManage} onclose={()=>people=null} onsaved={()=>void openPeople()}/>{/if}

<Dialog.Root bind:open={folderOpen}><Dialog.Content class="sm:max-w-sm"><Dialog.Header><Dialog.Title>New folder</Dialog.Title><Dialog.Description>For a customer, a collection or a designer. The owner says who sees it.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={makeFolder}><Input bind:value={folderName} placeholder="Folder name" aria-label="Folder name" required maxlength={120}/><div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>folderOpen=false}>Cancel</Button><Button type="submit" disabled={busy||!folderName.trim()}>Create</Button></div></form></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!renaming,v=>{if(!v)renaming=null}}><Dialog.Content class="sm:max-w-sm"><Dialog.Header><Dialog.Title>Rename</Dialog.Title></Dialog.Header>
 <form class="grid gap-3" onsubmit={saveRename}><Input bind:value={renameText} aria-label="Name" required maxlength={200}/><div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>renaming=null}>Cancel</Button><Button type="submit" disabled={busy||!renameText.trim()}>Save</Button></div></form></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!deleting,v=>{if(!v)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title class="break-words">Delete <span translate="no">{deleting?.name}</span>?</Dialog.Title><Dialog.Description>{deleting?.type==='folder'?'The folder and every design in it are removed from the server for good.':'The design and its file are removed from the server for good.'}</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>deleting=null}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={remove}>Delete</Button></div></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={clearing}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {many(chosen.length,'item')}?</Dialog.Title><Dialog.Description>{chosen.some(i=>i.type==='folder')?'The designs and folders you ticked, with every design in those folders,':'The designs you ticked and their files'} are removed from the server for good.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>clearing=false}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={()=>void removeAll()}>Delete</Button></div></Dialog.Content></Dialog.Root>

