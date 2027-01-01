<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowLeft, BookImage, CheckCheck, ChevronDown, ChevronRight, CloudDownload, Download, DraftingCompass, Eye, FileText, Folder, FolderInput, FolderOpen, FolderPlus, Gem, Link as LinkIcon, ListChecks, Pencil, Plus, RefreshCw, RotateCcw, Search, Stamp, Star, Tags, Trash2, Upload, UserRoundCheck, Users, WandSparkles, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button, buttonVariants } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as Empty from '$lib/components/ui/empty';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { Toggle } from '$lib/components/ui/toggle';
 import CadCategories from './CadCategories.svelte';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 import CadGive from './CadGive.svelte';
 import CadPeople from './CadPeople.svelte';
 import CategoryChips from './CategoryChips.svelte';
 import DropHint from './DropHint.svelte';
 import FileGlyph from './FileGlyph.svelte';
 import FileMarks from './FileMarks.svelte';
 import FileViewMenu from './FileViewMenu.svelte';
 import FolderCard from './FolderCard.svelte';
 import ItemMenu from './ItemMenu.svelte';
 import MoveTo from './MoveTo.svelte';
 import PickBar from './PickBar.svelte';
 import StorageAccess from './StorageAccess.svelte';
 import StorageDetails from './StorageDetails.svelte';
 import StoragePreview from './StoragePreview.svelte';
 import StorageShare from './StorageShare.svelte';
 import TableMenu from './TableMenu.svelte';
 import UploadBar from './UploadBar.svelte';
 import UploadFiles from './UploadFiles.svelte';
 import { api, type Reply } from '$lib/api';
 import { brochurePicks } from '$lib/brochurepicks';
 import { droparea, tilearea, type Dropped } from '$lib/dropfiles';
 import { FilePicks, many as count } from '$lib/filepicks.svelte';
 import { byName, FileView, largest } from '$lib/fileview.svelte';
 import { go, route, pageMemory } from '$lib/router.svelte';
 import { heldFor } from '$lib/held';
 import type { MenuList } from '$lib/rowmenu';
 import { designCode, designCost, download, downloadAll, fileType, readDesignCode, shortName, sizeText, stonesTotal, tilePicture, type CadHome, type StorageItem, type StorageList } from '$lib/storage';
 import { bytes, canWrite, dateLabel, grams, money } from '$lib/types';
 import { drawable, undrawn, Uploads, type UploadPlan } from '$lib/uploads.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { downloading } from '$lib/waiting.svelte';
 // The CAD Designer: the company's jewellery designs, seen as designs. They are files of Storage, in a folder of its own (/storage shows
 // the same ones), so they count to its space and follow its rules: a folder, a design or a link is for whom it is given to. The stones,
 // weight, size, category and pictures of a design are the file's details. What a person may do comes with each item from the API, which
 // checks it again. Every design has an ID of its own (CAD-…), to find it by. The dies made from the designs are the Dies page's, with their
 // own codes and QR stickers (DiesPage.svelte): a new die starts from a design here. Several designs can be ticked at once, to give
 // people access to them, sort them, move them or delete them: by the box on each, or with Ctrl or Shift and a click as in a computer's own
 // folders (filepicks.svelte.ts). What is on the page is dragged onto a folder, or onto the way up to it, to move it there; files and
 // folders from the computer can be dropped anywhere on the page, or on a folder in it, which takes them at once. The browser draws the pictures of a 3D file as it goes up
 // (uploads.svelte.ts), and the dies show those same pictures.
 let {store}:{store:WorkspaceStore}=$props();
 let home=$state.raw<CadHome>(untrack(()=>heldFor(store).get<CadHome>('cad-home'))??{folderId:'',designs:0,categories:[],canEdit:false,canManage:false,canTeam:false});
 // The folder being looked at ('' the CAD Designer's own), and what is searched for in all of them. The folder is in the address
 // (/cad?folder=<id>), so Back goes from a folder to the one it was opened from, as it was left, with the list read last while it is
 // asked for again.
 type Kept={q:string;category:string;taken:''|'done';limit:number};
 let memory=pageMemory<Kept>('cad');const was=memory.was,held=untrack(()=>heldFor(store));
 let folder=$derived(route.query.get('folder')??'');let q=$state(was?.q??'');let category=$state(was?.category??'');let taken=$state<''|'done'>(was?.taken??'');
 const asks=()=>new URLSearchParams({parent:folder||'cad',within:'cad',...(q.trim()?{q:q.trim()}:{}),...(category?{category}:{}),...(taken?{state:taken}:{})});
 let data=$state.raw<StorageList>(untrack(()=>held.get<StorageList>(`cad?${asks()}`))??{items:[],breadcrumbs:[],usedBytes:0,limitBytes:200<<20,unlimited:false,categories:[],waiting:0,canAdd:false,canManage:false});
 let loading=$state(untrack(()=>!held.get(`cad?${asks()}`)));let failed=$state('');let busy=$state(false);let limit=$state(was?.limit??60);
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
 // The order they stand in, chosen on this device. The downloaded ones come as they were taken, the last first.
 const orders=[['name','Name'],['new','Newest first'],['weight','Heaviest first'],['cost','Highest cost first']] as const;
 const view=new FileView('cad','tiles',orders);let priceable=$derived(home.categories.some(c=>c.pricePaise));
 let sorts=$derived(orders.filter(([k])=>k!=='cost'||priceable));
 const since=(i:StorageItem)=>new Date(i.createdAt).getTime();
 function inOrder(list:StorageItem[]){if(taken)return list;
  return list.toSorted(view.sort==='new'?largest(since):view.sort==='weight'?largest(i=>i.specs?.weightMg??0):view.sort==='cost'&&priceable?largest(i=>designCost(i,home.categories)):byName)}
 let folders=$derived(inOrder(data.items.filter(i=>i.type==='folder')));let designs=$derived(inOrder(data.items.filter(i=>i.type==='file')));
 // Many folders over the designs would push them off the screen: the first few show, the rest when asked for.
 const few=8;let allFolders=$state(false);let shownFolders=$derived(allFolders||!designs.length||folders.length<=few?folders:folders.slice(0,few));
 // Categories are a row of buttons while they can be found that way; more of them than this are a searchable box.
 let categories=$derived(home.canEdit?home.categories:home.categories.filter(c=>c.count));let chips=$derived(categories.length<=12);
 let title=$derived(!anywhere?trail.at(-1)?.name??'All designs':q.trim()?'Search results':category||'Downloaded');

 // ----- the list -----
 let asked=0;
 async function load(){const n=++asked;
  const p=asks();
  try{
   const [h,r]=await Promise.all([api<Reply<CadHome>>('/storage/cad'),api<Reply<StorageList>>(`/storage?${p}`)]);
   held.set('cad-home',h.data);held.set(`cad?${p}`,r.data);
   if(n===asked){home=h.data;data=r.data;failed='';
    picks.refresh(r.data.items)}
  }catch(e){if(n!==asked)return;
   // The folder went away, or was closed to this person: back to the top.
   if(folder&&(e as {status?:number}).status===404){go('/cad',true);return}
   failed=(e as Error).message}
  finally{if(n===asked)loading=false}}
 // Another person or tab changed a design: the list reads again. Typing in the search waits a moment.
 $effect(()=>{void store.changes.storage;const last=held.get<StorageList>(`cad?${asks()}`);if(last)untrack(()=>{data=last;loading=false});const t=setTimeout(()=>untrack(()=>void load()),q?250:0);return()=>clearTimeout(t)});
 let listed=untrack(()=>asks().toString());
 $effect(()=>{const now=asks().toString();if(now!==listed){listed=now;limit=60;allFolders=false}});
 // Another entry of the history on this same page: a folder opened, or gone back to.
 $effect(()=>{void route.key;untrack(()=>{memory=pageMemory<Kept>('cad');const w=memory.was;if(!w)return;q=w.q??'';category=w.category??'';taken=w.taken??'';listed=asks().toString();limit=w.limit??60})});
 $effect(()=>{void route.key;const now={q,category,taken,limit};untrack(()=>memory.keep(now))});
 function openFolder(id:string){q='';category='';taken='';go(id?`/cad?folder=${encodeURIComponent(id)}`:'/cad')}
 async function run(call:()=>Promise<unknown>){busy=true;try{const r=await call() as Reply;toast.success(r?.message||'Saved');await load();return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 async function makeFolder(e:SubmitEvent){e.preventDefault();if(await run(()=>api('/storage/folders','POST',{parentId:here,name:folderName.trim()}))){folderName='';folderOpen=false}}
 async function saveRename(e:SubmitEvent){e.preventDefault();const r=renaming;if(r&&await run(()=>api(`/storage/${r.id}`,'PATCH',{name:renameText.trim()})))renaming=null}
 async function remove(){const d=deleting;if(d&&await run(()=>api(`/storage/${d.id}`,'DELETE')))deleting=null}
 async function sheet(item:StorageItem){try{await downloading(`design:${item.id}`,async()=>(await import('$lib/designpdf')).exportDesignPDF(item,store.company.name),'PDF')}catch(e){toast.error((e as Error).message)}}
 // A design is marked downloaded once somebody who only downloads has it: the list says so a moment later.
 function take(item:StorageItem){download(item);if(item.oneTime||item.specs)setTimeout(()=>void load(),1500)}
 // Everything in the CAD Designer's own folder, and that folder, with who is named on each, whatever is open or searched for now.
 async function openPeople(){busy=true;try{const r=(await api<Reply<StorageList>>('/storage?parent=cad&within=cad&state=all')).data;people={all:r.items,home:r.breadcrumbs.at(-1)}}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 // sending: the files dropped or chosen and the folder they were dropped on, for the upload window to ask the rest.
 let sending=$state.raw<{files:Dropped[];folder:string}|null>(null);let over=$state(false);
 let homeClosed=$derived(!!data.breadcrumbs.find(b=>b.cad)?.private);
 const drop=(files:Dropped[],to=here)=>{if(!uploads.now&&!sending&&!detailing)sending={files,folder:to}};
 // Files let go on a folder, or inside an open one, have their place already: they go up at once, public unless the folder is private, and
 // the owner can still make them private in the bar that shows them (UploadBar). At the top, and in a search, the window asks where to.
 let openTo=$derived(!anywhere&&trail.length&&data.canAdd?trail.at(-1):undefined);
 function dropInto(files:Dropped[],to:StorageItem){picks.over=null;if(anywhere){drop(files,to.id);return}
  if(uploads.now||busy){toast.error('Other files are on their way up. Drop these once they are there.');return}
  void upload({files,folder:to.id,closed:!!to.private||data.breadcrumbs.some(b=>b.private),hide:false},true)}
 const dropped=(files:Dropped[])=>{if(openTo)dropInto(files,openTo);else if(mayAdd)drop(files)};
 // The files go up while the page can be used, then the page goes to where they are and their pictures are drawn. stay: they were
 // dropped on a folder, and the page stays where it is, for the next ones.
 async function upload(plan:UploadPlan,stay=false){sending=null;const {good,folder:to}=await uploads.carry(plan,data);if(!good.length||stay)void load();else goTo(to);
  if(good.length)if(await uploads.draw(store,good))void load()}
 function goTo(id:string){const want=id===home.folderId?'':id;if(anywhere||want!==folder)openFolder(want);void load()}
 async function replaceFile(e:Event&{currentTarget:HTMLInputElement}){const files=[...(e.currentTarget.files??[])],on=replacing;e.currentTarget.value='';replacing=null;
  if(!files.length||!on)return;busy=true;const good=await uploads.send(files,{replace:on.id},data);busy=false;await load();if(await uploads.draw(store,good))void load()}
 // Designs without a picture, those from before pictures drew themselves among them: drawn when asked, as each file is read again.
 let bare=$derived(designs.filter(undrawn));
 // Drawing one that has pictures already adds the new ones after them.
 async function drawThese(list:StorageItem[]){if(await uploads.draw(store,list.filter(drawable).map(item=>({item}))))void load()}
 // ----- several at once -----
 let giving=$state.raw<StorageItem[]|null>(null);let clearing=$state(false);let into=$state('');
 let mayDies=$derived(canWrite(store.user?.role??'','dies'));
 // The tiles in the order they are seen, for a range of them and for the right-click menu.
 let order=$derived([...shownFolders,...designs.slice(0,limit)]);
 const open=(item:StorageItem)=>{if(item.type==='folder')openFolder(item.id);else preview=item};
 const picks=new FilePicks(()=>order,open,()=>load());
 let chosen=$derived(picks.chosen);let chosenDesigns=$derived(chosen.filter(i=>i.type==='file'));
 let working=$derived(busy||picks.busy);let mayChange=$derived(!!chosen.length&&chosen.every(i=>i.canChange));let takeable=$derived(chosenDesigns.filter(i=>i.canDownload));
 const many=(n:number,one='design')=>count(n,one);
 const sortInto=(name:string)=>picks.each(chosenDesigns,i=>api(`/storage/${i.id}`,'PATCH',{specs:{...i.specs,category:name}}),n=>`${many(n)} in ${name}`,{keep:true});
 async function removeAll(){await picks.remove(chosen);clearing=false}
 const mouse=matchMedia('(pointer: fine)').matches;
 // For a folder on the page, or one on the way up to it: what is held over it, and what is let go on it.
 const target=(id:string,name:string,mayGo:boolean)=>tilearea(()=>picks.lands(id,mayGo&&!!id),()=>void picks.move(picks.dragged,id,name),picks.hold(id,name));

 const takeAll=()=>downloading('cad:many',async()=>{busy=true;await downloadAll(takeable.slice(0,20));busy=false;setTimeout(()=>void load(),1500)});
 function toBrochure(){brochurePicks.designs=chosenDesigns.map(i=>i.id);go('/pdf-maker?from=cad')}

 // ----- what can be done with one -----
 // A tile's "…" menu and its right-click menu (a long press on a phone) hold the same choices. Right-clicking one of several that are
 // ticked offers what the bar (PickBar.svelte) does with all of them.
 function actions(item:StorageItem):MenuList{const file=item.type==='file',mine=!!item.canChange;return [
  {label:'Open',icon:file?Eye:FolderOpen,run:()=>open(item)},
  file&&item.canDownload&&{label:item.oneTime?'Download once':'Download',icon:Download,run:()=>take(item)},
  {label:picks.picked.has(item.id)?'Untick':'Select',icon:ListChecks,run:()=>picks.pick(item)},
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
  {label:'Untick all',icon:X,run:()=>picks.stop(),separator:true},
  mayChange&&{label:`Delete ${many(chosen.length,'item')}`,icon:Trash2,danger:true,run:()=>clearing=true}];
 const menu=(item:StorageItem)=>picks.picked.has(item.id)&&chosen.length>1?together():actions(item);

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

 // A step of the way up while things are dragged: black once they are held over it, as the folders are.
 const crumb=(id:string)=>picks.over?.id===id?'bg-black text-white hover:bg-black hover:text-white':picks.dragged.length?'border-foreground border-dashed':'text-muted-foreground';
 const carried=(i:StorageItem)=>picks.dragged.some(d=>d.id===i.id);
 // The list's column of boxes to tick: there for a mouse at any time, for a finger once Select is pressed.
 const box=$derived(['w-9 p-0',!picks.on&&'pointer-coarse:hidden']);
 const tiles='grid grid-cols-2 gap-2.5 sm:grid-cols-[repeat(auto-fill,minmax(13.5rem,1fr))] sm:gap-3';

 // ----- what can be done with the page -----
 // Buttons at the top on a computer; on a phone they are in one "…" menu, so the designs start higher on the screen.
 let tools=$derived<{label:string;icon:typeof Users;run:()=>unknown}[]>([
  ...(home.canManage&&current&&!anywhere?[{label:trail.length?'Who can see this folder':'Who can see all designs',icon:UserRoundCheck,run:()=>allowing=current??null}]:[]),
  ...(home.canTeam?[{label:'People',icon:Users,run:openPeople}]:[]),
  ...(home.canEdit?[{label:'Categories',icon:Tags,run:()=>sorting=true}]:[]),
  ...(home.designs?[{label:'PDF brochure',icon:BookImage,run:()=>go('/pdf-maker?from=cad')}]:[])]);
</script>

{#snippet add(Icon:typeof Users,label:string,what:string,run:()=>unknown)}<DropdownMenu.Item class="justify-start gap-3 py-2" onSelect={()=>void run()}><Icon class="text-muted-foreground"/><span class="grid"><span class="font-medium">{label}</span><span class="label">{what}</span></span></DropdownMenu.Item>{/snippet}
{#snippet thumb(item:StorageItem,style:string)}{const pic=$derived(tilePicture(item))}{#if pic}<img src={pic} alt="" draggable={false} loading="lazy" decoding="async" class={`bg-muted object-cover ${style}`}/>{:else}<span class={`bg-muted text-muted-foreground grid place-items-center ${style}`}><FileGlyph {item} class="size-2/5 max-h-10 max-w-10"/></span>{/if}{/snippet}

<div class="relative" {@attach droparea(dropped,on=>over=on&&(!!openTo||mayAdd))}>
 <DropHint {picks} files={over} into={openTo?.name}/>
 <div class="grid gap-4">
 <!-- Where one is: the folder's own name, with the way back up over it, each step of which takes what is dragged onto it. -->
 <div class="grid gap-1">
  {#if trail.length&&!anywhere}<nav class="-ml-2.5 flex min-w-0 flex-wrap items-center" aria-label="Folders above this one">
   <Button {@attach target(home.folderId,'All designs',home.canEdit)} variant="ghost" size="sm" class={crumb(home.folderId)} onclick={()=>openFolder('')}><ArrowLeft data-icon="inline-start"/>All designs</Button>
   {#each trail.slice(0,-1) as b (b.id)}<ChevronRight class="text-muted-foreground size-4 shrink-0"/><Button {@attach target(b.id,b.name,!!b.canChange)} variant="ghost" size="sm" class={['max-w-48',crumb(b.id)]} onclick={()=>openFolder(b.id)}><span class="truncate" translate="no">{b.name}</span></Button>{/each}
  </nav>{/if}
  <div class="flex items-start justify-between gap-3">
   <div class="grid min-w-0 gap-1"><h2 class="truncate text-2xl font-semibold tracking-tight" translate={!anywhere&&trail.length||title===category?'no':undefined}>{title}</h2>
    <div class="flex min-h-5 flex-wrap items-center gap-1.5">
     {#if anywhere}<span class="label">Looking in every folder</span><Button variant="link" size="xs" class="h-auto px-0 underline" onclick={()=>openFolder(folder)}>Show the folders</Button>
     {:else}{#if !trail.length}<span class="label">{many(home.designs)}</span>{/if}{#if current&&home.canManage}<FileMarks item={current}/>{/if}{/if}
    </div></div>
   <div class="flex shrink-0 items-center gap-2">
    {#each tools as t (t.label)}<Button variant="outline" class="max-xl:hidden" disabled={busy} onclick={()=>void t.run()}><t.icon data-icon="inline-start"/>{t.label}</Button>{/each}
    {#if tools.length}<div class="xl:hidden"><ItemMenu name={title} class="border size-9 pointer-coarse:size-10 hover:bg-muted" choices={()=>tools}/></div>{/if}
    {#if mayAdd}<DropdownMenu.Root><DropdownMenu.Trigger class={buttonVariants()} disabled={busy}><Plus data-icon="inline-start"/>Add<ChevronDown data-icon="inline-end"/></DropdownMenu.Trigger>
     <DropdownMenu.Content align="end" class="w-72">{@render add(Gem,'Upload a design','One file, with its stones, weight and pictures',()=>detailing='new')}{@render add(Upload,'Upload files','Several files at once, or whole folders',()=>drop([]))}<DropdownMenu.Separator/>{@render add(FolderPlus,'New folder','For a customer, a collection or a designer',()=>{folderName='';folderOpen=true})}</DropdownMenu.Content></DropdownMenu.Root>{/if}
   </div>
  </div>
  <input bind:this={replaceInput} type="file" class="hidden" aria-hidden="true" tabindex="-1" onchange={replaceFile}/>
 </div>

 <UploadBar {uploads} canManage={home.canManage} onchanged={()=>void load()}/>

 <div class="grid gap-3">
  <div class="flex items-center gap-2">
   <label class="relative min-w-0 flex-1"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" placeholder="Search by name, ID, category or stone" aria-label="Search the designs" bind:value={q} onkeydown={e=>{const code=e.key==='Enter'?readDesignCode(q):'';if(code){q='';void openCode(code)}}}/></label>
   <FileViewMenu {view} {sorts} fixed={taken?'Last downloaded first':''}/>
   {#if data.items.length||picks.on}<Button variant={picks.on?'default':'outline'} class="max-sm:size-10 max-sm:px-0" aria-pressed={picks.on} aria-label={picks.on?'Stop selecting':'Select'} title={picks.on?'Stop selecting':'Select several'} onclick={()=>picks.on?picks.stop():picks.mode=true}><ListChecks/><span class="max-sm:hidden">{picks.on?'Done':'Select'}</span></Button>{/if}
  </div>
  <div class="flex items-center gap-2">
   {#if categories.length&&chips}<CategoryChips {categories} bind:value={category}/>{:else if categories.length}<div class="min-w-0 flex-1 sm:max-w-72"><CadCategoryPicker {categories} bind:value={category} placeholder="All categories"/></div>{/if}
   <Toggle variant="outline" size="sm" class={['ml-auto shrink-0 rounded-full px-3 aria-pressed:border-black aria-pressed:bg-black aria-pressed:text-white pointer-coarse:h-9',!categories.length&&'ml-0']} aria-label="Downloaded" title="Only what somebody has downloaded" bind:pressed={()=>taken==='done',v=>taken=v?'done':''}><CloudDownload/><span class="max-sm:hidden">Downloaded</span></Toggle>
  </div>
 </div>

 {#if failed}<div class="grid justify-items-center gap-2 rounded-lg border py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={()=>void load()}>Try again</Button></div>
 {:else if loading}<div class={tiles}>{#each Array(8) as _,i (i)}<div class="grid gap-2"><Skeleton class="aspect-square rounded-lg"/><Skeleton class="h-4 w-2/3"/><Skeleton class="h-3 w-1/2"/></div>{/each}</div>
 {:else if !data.items.length}
  <Empty.Root class="border py-14"><Empty.Header class="max-w-md"><Empty.Media variant="icon"><DraftingCompass/></Empty.Media>
   <Empty.Title>{anywhere?'No design matches':folder?'This folder is empty':mayAdd?'No designs yet':'No designs are open to you yet'}</Empty.Title>
   {#if !anywhere}<Empty.Description>{mayAdd?'Drop your 3DM, STL, STEP or any other files here, or whole folders of them. Folders keep the designs of a customer or a collection together, each open to whom you choose.':'Ask the owner to give you a folder or a design. Other files given to you are in Storage.'}</Empty.Description>{/if}</Empty.Header>
   {#if anywhere}<Button size="sm" variant="outline" onclick={()=>openFolder(folder)}>Show the folders</Button>{:else if mayAdd}<Button size="sm" onclick={()=>detailing='new'}><Gem data-icon="inline-start"/>Upload a design</Button>{:else if !folder}<Button size="sm" variant="outline" href="/storage">Open Storage</Button>{/if}</Empty.Root>
 {:else}
  <!-- Shift with a click ticks a range; without this the browser would mark the words between as text. -->
  <TableMenu rows={order} {menu}><div class="grid gap-5" role="presentation" onmousedown={e=>{if(e.shiftKey)e.preventDefault()}} ondragend={()=>picks.drop()}>
  {#if folders.length}<section class="grid gap-2" aria-label="Folders"><div class="grid grid-cols-2 gap-2 sm:grid-cols-[repeat(auto-fill,minmax(13.5rem,1fr))] sm:gap-3">{#each shownFolders as f,n (f.id)}<FolderCard folder={f} {picks} choices={()=>menu(f)} free={picks.lands(f.id,!!f.canChange)} data-menu={n} draggable={mouse&&!!f.canChange} ondragstart={e=>picks.lift(e,f)} {@attach droparea(files=>{if(f.canChange)dropInto(files,f)},on=>picks.hold(f.id,f.name)(on&&!!f.canChange))} {@attach target(f.id,f.name,!!f.canChange)}/>{/each}</div>
   {#if shownFolders.length<folders.length}<Button variant="ghost" size="sm" class="justify-self-start" onclick={()=>allFolders=true}><ChevronDown data-icon="inline-start"/>Show all {folders.length} folders</Button>{/if}</section>{/if}
  {#if designs.length}<section class="grid gap-2.5" aria-label="Designs">
   <!-- The totals are of the designs right below: their finished weight, and what they cost at their categories' prices. -->
   <div class="flex min-h-8 flex-wrap items-center gap-x-3 gap-y-1 text-sm"><h3 class="font-medium">{many(designs.length)}</h3>
    {#if !picks.on}{#if weightOf(designs)}<span class="text-muted-foreground tabular-nums">{grams(weightOf(designs))}</span>{/if}{#if shownCost}<span class="font-semibold tabular-nums" title="Each design's weight at its category's price a gram">{money(shownCost)}</span>{#if priced<designs.length}<span class="label">{designs.length-priced} without a weight or a price</span>{/if}{/if}
     {#if bare.length&&!uploads.drawing}<Button size="sm" variant="outline" class="ml-auto" onclick={()=>void drawThese(bare)}><WandSparkles data-icon="inline-start"/>{bare.length===1?'Draw the missing picture':`Draw ${bare.length} missing pictures`}</Button>{/if}{/if}</div>

   {#if view.layout==='tiles'}<div class={tiles}>
   {#each designs.slice(0,limit) as item,n (item.id)}{const s=$derived(item.specs)}{const cost=$derived(designCost(item,home.categories))}{const on=$derived(picks.picked.has(item.id))}{const size=$derived(sizeText(s))}
    <article data-menu={shownFolders.length+n} draggable={mouse&&!!item.canChange} ondragstart={e=>picks.lift(e,item)} class={['group/tile flex min-w-0 flex-col overflow-hidden rounded-lg border bg-white transition hover:shadow-md',on&&'border-foreground ring-1 ring-foreground',carried(item)&&'opacity-40']}>
     <div class="relative border-b">
      <button type="button" class="block w-full cursor-pointer" aria-label={picks.on?`${on?'Untick':'Tick'} ${item.name}`:`Open ${item.name}`} aria-pressed={picks.on?on:undefined} onclick={e=>picks.tap(e,item)}>{@render thumb(item,'aspect-square w-full')}</button>
      <label class={['absolute top-2 left-2 cursor-pointer place-items-center rounded bg-white p-1.5 shadow-sm',picks.on?'grid':'hidden pointer-fine:group-hover/tile:grid pointer-fine:group-focus-within/tile:grid']}><Checkbox checked={on} onCheckedChange={()=>picks.pick(item)} aria-label={`Select ${item.name}`}/></label>
      <div class="pointer-events-none absolute bottom-2 left-2 flex max-w-[calc(100%-1rem)] flex-wrap items-center gap-1 *:pointer-events-auto">{#if fileType(item)}<span class="text-muted-foreground rounded bg-white/85 px-1.5 py-0.5 text-[11px] font-medium" translate="no">{fileType(item)}</span>{/if}<FileMarks {item} short/></div>
      <div class="absolute top-1.5 right-1.5"><ItemMenu name={item.name} class="bg-white/90 text-black shadow-sm hover:bg-white" choices={()=>menu(item)}/></div>
     </div>
     <div class="flex min-w-0 flex-1 flex-col gap-0.5 p-3">
      <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" title={item.name} translate="no" onclick={e=>picks.tap(e,item)}>{shortName(item)}</button>
      <p class="label truncate" translate="no">{#if s?.category}{s.category}{' · '}{/if}<span class="font-mono">{designCode(item)}</span></p>
      {#if s?.weightMg||s?.stones?.length}<p class="mt-1 flex min-w-0 items-center gap-x-2.5 tabular-nums">{#if s.weightMg}<span class="shrink-0">{grams(s.weightMg)}</span>{/if}{#if s.stones?.length}<span class="text-muted-foreground flex min-w-0 items-center gap-1" title={stonesTotal(s)}><Gem class="size-3.5 shrink-0"/><span class="truncate">{stonesTotal(s)}</span></span>{/if}</p>{/if}
      {#if size}<p class="label truncate" title={size}>{size}</p>{/if}
      <div class="mt-auto flex min-h-9 items-end justify-between gap-2 pt-1">{#if cost}<span class="truncate py-1 text-base font-semibold tabular-nums" title="Its weight at the category's price a gram">{money(cost)}</span>{:else}<span class="label py-1.5">{bytes(item.size)}</span>{/if}{#if item.canDownload}<Button variant="ghost" size="icon-sm" class="-mr-1.5 -mb-1" aria-label={`Download ${item.name}`} title={`Download · ${bytes(item.size)}`} onclick={()=>take(item)}><Download/></Button>{/if}</div>
     </div>
    </article>{/each}
   </div>
   {:else}<div class="overflow-hidden rounded-lg border bg-white"><table class="w-full text-left">
    <thead class="label max-md:hidden"><tr class="border-b"><th class={box}><span class="sr-only">Select</span></th><th class="py-2 pr-3 pl-2 font-medium">Design</th><th class="px-3 py-2 font-medium max-lg:hidden">Stones</th><th class="px-3 py-2 font-medium max-xl:hidden">Size</th><th class="px-3 py-2 text-right font-medium">Weight</th>{#if priceable}<th class="px-3 py-2 text-right font-medium">Cost</th>{/if}<th class="w-px"><span class="sr-only">Actions</span></th></tr></thead>
    <tbody>{#each designs.slice(0,limit) as item,n (item.id)}{const s=$derived(item.specs)}{const cost=$derived(designCost(item,home.categories))}{const on=$derived(picks.picked.has(item.id))}
     <tr data-menu={shownFolders.length+n} draggable={mouse&&!!item.canChange} ondragstart={e=>picks.lift(e,item)} class={['hover:bg-muted/50 border-b last:border-0',on&&'bg-muted',carried(item)&&'opacity-40']}>
      <td class={box}><label class="grid w-10 cursor-pointer place-items-center py-4 pl-2"><Checkbox checked={on} onCheckedChange={()=>picks.pick(item)} aria-label={`Select ${item.name}`}/></label></td>
      <td class="w-full max-w-0 p-0"><button type="button" class="flex w-full min-w-0 items-center gap-3 py-2 pr-2 pl-2 text-left" title={item.name} onclick={e=>picks.tap(e,item)}>{@render thumb(item,'size-12 shrink-0 rounded-md border')}
       <span class="min-w-0 flex-1"><span class="flex min-w-0 items-center gap-1.5"><span class="truncate font-medium" translate="no">{shortName(item)}</span><span class="flex shrink-0 gap-1 empty:hidden max-sm:hidden"><FileMarks {item}/></span></span>
        <span class="label block truncate" translate="no">{#if s?.category}{s.category}{' · '}{/if}<span class="font-mono">{designCode(item)}</span>{#if fileType(item)}{' · '}{fileType(item)}{/if}</span>
        <span class="block truncate tabular-nums md:hidden">{[s?.weightMg?grams(s.weightMg):'',cost?money(cost):''].filter(Boolean).join(' · ')}</span></span></button></td>
      <td class="text-muted-foreground px-3 whitespace-nowrap max-lg:hidden">{stonesTotal(s)||'—'}</td><td class="text-muted-foreground px-3 whitespace-nowrap max-xl:hidden">{sizeText(s)||'—'}</td>
      <td class="px-3 text-right whitespace-nowrap tabular-nums max-md:hidden">{s?.weightMg?grams(s.weightMg):'—'}</td>{#if priceable}<td class="px-3 text-right font-medium whitespace-nowrap tabular-nums max-md:hidden">{cost?money(cost):'—'}</td>{/if}
      <td class="w-px pr-2"><div class="flex items-center justify-end">{#if item.canDownload}<Button variant="ghost" size="icon-sm" class="max-sm:hidden" aria-label={`Download ${item.name}`} title={`Download · ${bytes(item.size)}`} onclick={()=>take(item)}><Download/></Button>{/if}<ItemMenu name={item.name} choices={()=>menu(item)}/></div></td>
     </tr>{/each}</tbody></table></div>{/if}
   {#if designs.length>limit}<Button variant="outline" class="justify-self-center" onclick={()=>limit+=60}>Show more ({designs.length-limit})</Button>{/if}
  </section>{/if}
  </div></TableMenu>
 {/if}

 {#if !loading&&!failed}<p class="label">{data.ownLimit?'Your files: ':''}{bytes(data.usedBytes)} of {data.unlimited?'unlimited':bytes(data.limitBytes)} Storage used · <a class="underline underline-offset-2" href="/storage">Open Storage</a></p>{/if}
 </div>

 <PickBar {picks} items={data.items}>
  {#snippet facts()}{#if weightOf(chosenDesigns)}<span class="label text-sm tabular-nums">{grams(weightOf(chosenDesigns))}</span>{/if}{#if costOf(chosenDesigns)}<span class="text-sm font-semibold tabular-nums">{money(costOf(chosenDesigns))}</span>{/if}{/snippet}
  {#if home.canManage}<Button size="sm" disabled={working} onclick={()=>giving=chosen}><UserRoundCheck data-icon="inline-start"/>Give access</Button>{/if}
  {#if home.canEdit&&home.categories.length&&chosenDesigns.length&&mayChange}<div class="w-52"><CadCategoryPicker categories={home.categories} bind:value={into} label="Put them in a category" placeholder="Put in a category…" onchange={name=>{queueMicrotask(()=>into='');if(name)void sortInto(name)}}/></div>{/if}
  <Button size="sm" variant="outline" disabled={working||!mayChange} onclick={()=>moving=chosen}><FolderInput data-icon="inline-start"/>Move to a folder</Button>
  {#if chosenDesigns.some(drawable)}<Button size="sm" variant="outline" disabled={working} title="Four pictures of each, from four angles" onclick={()=>void drawThese(chosenDesigns)}><WandSparkles data-icon="inline-start"/>Draw pictures</Button>{/if}
  <Button size="sm" variant="outline" disabled={working||!chosenDesigns.length} onclick={toBrochure}><BookImage data-icon="inline-start"/>PDF brochure</Button>
  <Button size="sm" variant="outline" disabled={working||!takeable.length} title={takeable.length>20?'The first 20 of them':undefined} onclick={()=>void takeAll()}><Download data-icon="inline-start"/>Download{takeable.length>20?' 20':''}</Button>
  <Button size="sm" variant="outline" class="text-destructive" disabled={working||!mayChange} onclick={()=>clearing=true}><Trash2 data-icon="inline-start"/>Delete</Button>
 </PickBar>
</div>

{#if detailing}<StorageDetails {store} cad item={detailing==='new'?null:detailing} parentId={here} home={home.folderId} {homeClosed} boss={home.canManage} {category} categories={home.categories} onclose={()=>detailing=null} onsaved={to=>{if(to===undefined)void load();else goTo(to)}}/>{/if}
{#if sending}<UploadFiles cad files={sending.files} folder={sending.folder} home={home.folderId} {homeClosed} boss={home.canManage} categories={home.categories} {category} onclose={()=>sending=null} onsend={plan=>void upload(plan)}/>{/if}
{#if allowing}<StorageAccess item={allowing} onclose={()=>allowing=null} onsaved={()=>void load()}/>{/if}
{#if sharing}<StorageShare item={sharing} onclose={()=>sharing=null} onsaved={()=>void load()}/>{/if}
{#if preview}<StoragePreview item={preview} business={store.company.name} ontake={take} onfresh={it=>data={...data,items:data.items.map(x=>x.id===it.id?it:x)}} onclose={()=>preview=null}/>{/if}
{#if giving}<CadGive items={giving} onclose={()=>giving=null} onsaved={()=>void load()}/>{/if}
{#if sorting}<CadCategories categories={home.categories} onclose={()=>sorting=false} onsaved={list=>{home.categories=list;if(category&&!list.some(c=>c.name===category))category='';void load()}}/>{/if}
{#if moving}<MoveTo items={moving} home={home.canEdit?home.folderId:''} {homeClosed} onclose={()=>moving=null} onmove={(to,name)=>{const list=moving??[];moving=null;void picks.move(list,to,name)}}/>{/if}
{#if people}<CadPeople {store} all={people.all} home={people.home} canManage={home.canManage} onclose={()=>people=null} onsaved={()=>void openPeople()}/>{/if}

<Dialog.Root bind:open={folderOpen}><Dialog.Content class="sm:max-w-sm"><Dialog.Header><Dialog.Title>New folder</Dialog.Title><Dialog.Description>For a customer, a collection or a designer. The owner says who sees it.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={makeFolder}><Input bind:value={folderName} placeholder="Folder name" aria-label="Folder name" required maxlength={120}/><div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>folderOpen=false}>Cancel</Button><Button type="submit" disabled={busy||!folderName.trim()}>Create</Button></div></form></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!renaming,v=>{if(!v)renaming=null}}><Dialog.Content class="sm:max-w-sm"><Dialog.Header><Dialog.Title>Rename</Dialog.Title></Dialog.Header>
 <form class="grid gap-3" onsubmit={saveRename}><Input bind:value={renameText} aria-label="Name" required maxlength={200}/><div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>renaming=null}>Cancel</Button><Button type="submit" disabled={busy||!renameText.trim()}>Save</Button></div></form></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!deleting,v=>{if(!v)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title class="break-words">Delete <span translate="no">{deleting?.name}</span>?</Dialog.Title><Dialog.Description>{deleting?.type==='folder'?'The folder and every design in it are removed from the server for good.':'The design and its file are removed from the server for good.'}</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>deleting=null}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={remove}>Delete</Button></div></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={clearing}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {many(chosen.length,'item')}?</Dialog.Title><Dialog.Description>{chosen.some(i=>i.type==='folder')?'The designs and folders you ticked, with every design in those folders,':'The designs you ticked and their files'} are removed from the server for good.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>clearing=false}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={()=>void removeAll()}>Delete</Button></div></Dialog.Content></Dialog.Root>

