<script lang="ts">
 import { onDestroy, untrack } from 'svelte';
 import { ArrowDown, ArrowUp, BookImage, Check, Download, DraftingCompass, Eye, ImageDown, LayoutGrid, LayoutList, Pencil, Plus, Printer, Save, Search, Table2, Trash2, X, Images } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Progress } from '$lib/components/ui/progress';
 import { Switch } from '$lib/components/ui/switch';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { api, type Reply } from '$lib/api';
 import type { BrochureItem, BrochureLook, BrochureStyle } from '$lib/brochure';
 import { brochurePicks, brochureUrl, type BrochureBody, type BrochureEdit, type BrochureLink, type BrochurePick as Pick } from '$lib/brochurepicks';
 import EditItem from './BrochureEdit.svelte';
 import BrochureLinks from './BrochureLinks.svelte';
 import { cadImage, cadProblem, cadTones, type CadTone } from '$lib/cadimage';
 import { printInBrowser } from '$lib/printroute';
 import { route, pageMemory } from '$lib/router.svelte';
 import { fileUrl, sizeText, stonesTotal, type StorageItem, type StorageList } from '$lib/storage';
 import { savePDF } from '$lib/waiting.svelte';
 import { canRead, canWrite, countsPieces, grams, groupPath, groupRange, groupRangeLabel, imageSrc, inGroupRange, money, percent, piecesOf, printAccents, qtyLabel, rangeLabel, rangesOf, rangeViews, settingsOf, weightRangeText, type ERPRecord, type Metal, type PrintAccent, type RangeGroup, type RangeMember, type RangeView } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // PDF Maker: a brochure of the business's products and CAD designs with their photos and facts (lib/brochure.ts draws it). Products come
 // in by category, by range group or one by one, designs from the CAD Designer. A design without a picture gets one drawn from its own
 // 3D file (lib/cadimage.ts), which can be kept as its picture. Each one's words and photos can be changed for the brochure
 // alone (BrochureEdit.svelte), and the brochure comes in four styles. What is in the brochure and how it looks stays on this device.
 let {store}:{store:WorkspaceStore}=$props();
 let company=$derived(store.company);let metal=$derived(store.metal);
 const mayProducts=untrack(()=>canRead(store.user?.role??'','products'));
 // A link shows the products to anyone who has it, so making one is for who may change them.
 const mayLink=untrack(()=>mayProducts&&canWrite(store.user?.role??'','products'));
 const most=500;

 // ---------- what is in the brochure ----------
 function saved<T>(key:string,none:T):T{try{return JSON.parse(localStorage.getItem(key)??'')??none}catch{return none}}
 const save=(key:string,v:unknown)=>{try{localStorage.setItem(key,JSON.stringify(v))}catch{/* no storage */}};
 const picksKey=untrack(()=>`annex:brochure:${store.company.id}`);
 let picks=$state.raw<Pick[]>(saved<Pick[]>(picksKey,[]));
 $effect(()=>save(picksKey,picks));
 let has=$derived(new Set(picks.map(p=>p.id)));
 function add(list:Pick[]){
  const all=new Map(picks.map(p=>[p.id,p])),before=all.size;let full=false;
  for(const p of list){const had=all.get(p.id);if(!had&&all.size>=most){full=true;continue}all.set(p.id,had?{...had,groups:[...new Set([...had.groups,...p.groups])]}:p)}
  picks=[...all.values()];const n=all.size-before;
  if(full)toast.error(`A brochure holds up to ${most}. The rest were left out.`);else if(n)toast.success(`Added ${n} to the brochure`);else toast.info('They are in the brochure already');
 }
 const drop=(id:string)=>picks=picks.filter(p=>p.id!==id);
 // Up or down past the next one listed: what was deleted since is still in picks, but not on the page.
 function move(id:string,by:number){const other=listed[listed.findIndex(p=>p.id===id)+by];if(!other)return;const a=picks.findIndex(p=>p.id===id),b=picks.findIndex(p=>p.id===other.id),next=[...picks];[next[a],next[b]]=[next[b],next[a]];picks=next}
 // Every metal's, so one brochure can hold gold and silver; adding goes by the metal the app is in.
 let products=$derived(new Map(store.records.filter(r=>r.kind==='products').map(r=>[r.id,r])));

 // ---------- adding products ----------
 // Come back to (Back), the page stands as it was left.
 type Kept={tab:string;way:'category'|'range'|'one';withPhoto:boolean;inStock:boolean;query:string;limit:number;designQuery:string;designCategory:string;designLimit:number;listLimit:number};
 const memory=pageMemory<Kept>('pdf-maker'),was=memory.was;
 let tab=$state(was?.tab??untrack(()=>!mayProducts||route.query.get('from')==='cad'?'designs':'products'));
 let way=$state<'category'|'range'|'one'>(was?.way??'category');let withPhoto=$state(was?.withPhoto??false);let inStock=$state(was?.inStock??false);
 const held=(s:{weightMg:number;pieces?:number;unfinished?:boolean})=>!s.unfinished&&(s.weightMg>0||(s.pieces??0)>0);
 let here=$derived(store.view.filter(r=>r.kind==='products').sort((a,b)=>a.name.localeCompare(b.name)));
 let offered=$derived(here.filter(p=>(!withPhoto||p.images?.length)&&(!inStock||(p.stocks??[]).some(held))));
 let categories=$derived.by(()=>{const m=new Map<string,ERPRecord[]>();for(const p of offered){const k=(p.category??'').trim();const l=m.get(k);if(l)l.push(p);else m.set(k,[p])}return [...m].sort((a,b)=>Number(!a[0])-Number(!b[0])||a[0].localeCompare(b[0]))});
 let views=$derived(rangeViews(company,store.records,metal));
 const fits=(m:RangeMember)=>(!withPhoto||!!m.product.images?.length)&&(!inStock||m.stocks.some(held));
 let ticked=$state<string[]>([]);let tickedGroups=$state<string[]>([]);
 const flip=(list:string[],ids:string[],on:boolean)=>on?[...new Set([...list,...ids])]:list.filter(x=>!ids.includes(x));
 // A group's ticks take the groups inside it along, as those are part of it.
 const family=(v:RangeView):string[]=>[v.group.id,...v.kids.flatMap(family)];
 let fromCategories=$derived(categories.filter(([name])=>ticked.includes(name)).flatMap(([,list])=>list.map((p):Pick=>({kind:'product',id:p.id,groups:['']}))));
 let fromGroups=$derived(views.filter(v=>tickedGroups.includes(v.group.id)).flatMap(v=>v.members.filter(fits).map((m):Pick=>({kind:'product',id:m.product.id,groups:[v.group.id]}))));
 let groupCount=$derived(new Set(fromGroups.map(p=>p.id)).size);
 // The first products to come in say how the brochure is grouped: as they were chosen.
 function addCategories(){if(!picks.length)by='category';add(fromCategories);ticked=[]}
 function addGroups(){if(!picks.length)by='range';add(fromGroups);tickedGroups=[]}
 let query=$state(was?.query??'');let limit=$state(was?.limit??24);
 let found=$derived.by(()=>{const q=query.trim().toLowerCase();return q?offered.filter(p=>`${p.name} ${p.code} ${p.category}`.toLowerCase().includes(q)):offered});
 // Looking for something else starts from the first few again; a page come back to keeps as many as were shown.
 let lookedFor=untrack(()=>`${query}|${withPhoto}|${inStock}`);
 $effect(()=>{const now=`${query}|${withPhoto}|${inStock}`;if(now!==lookedFor){lookedFor=now;limit=24}});

 // ---------- adding CAD designs ----------
 let designs=$state.raw<StorageItem[]>([]);let designsReady=$state(false);let designsFailed=$state('');
 let designQuery=$state(was?.designQuery??'');let designCategory=$state(was?.designCategory??'');let designLimit=$state(was?.designLimit??24);
 async function loadDesigns(){try{designs=(await api<Reply<StorageList>>('/storage?parent=cad&within=cad&state=all')).data.items.filter(i=>i.type==='file');designsFailed=''}catch(e){designsFailed=(e as Error).message}finally{designsReady=true}}
 $effect(()=>{void store.changes.storage;untrack(()=>void loadDesigns())});
 let designById=$derived(new Map(designs.map(d=>[d.id,d])));
 let designCategories=$derived([...new Set(designs.map(d=>d.specs?.category?.trim()??'').filter(Boolean))].sort((a,b)=>a.localeCompare(b)));
 let foundDesigns=$derived.by(()=>{const q=designQuery.trim().toLowerCase();return designs.filter(d=>(!designCategory||(d.specs?.category??'').trim()===designCategory)&&(!q||`${d.name} ${d.specs?.code??''} ${d.specs?.category??''}`.toLowerCase().includes(q)))});
 let designsFor=untrack(()=>`${designQuery}|${designCategory}`);
 $effect(()=>{const now=`${designQuery}|${designCategory}`;if(now!==designsFor){designsFor=now;designLimit=24}});
 const isPicture=(d:StorageItem)=>!!d.mime?.startsWith('image/')&&!!d.canDownload&&!d.oneTime;
 const designName=(d:StorageItem)=>d.name.replace(/\.[a-z0-9]{2,5}$/i,'');

 // ---------- pictures of CAD files ----------
 // One at a time, as a large file fills much of a phone's memory: a picture, or why there is none.
 type Drawn={blob:Blob;url:string}|{why:string};
 let drawn=$state.raw<Record<string,Drawn>>({});let drawing=$state('');let tone=$state<CadTone>(untrack(()=>/silver/i.test(store.metal)?'silver':'gold'));
 const bare=(d:StorageItem)=>!d.specs?.images?.length&&!isPicture(d);
 let waiting=$derived(picks.flatMap(p=>{const d=p.kind==='design'?designById.get(p.id):undefined;return d&&bare(d)&&!drawn[d.id]&&!cadProblem(d)?[d]:[]}));
 $effect(()=>{const next=waiting[0];if(next&&!drawing)untrack(()=>void draw(next))});
 async function draw(d:StorageItem){drawing=d.id;const metalOf=tone;let got:Drawn;
  try{const blob=await cadImage(d,metalOf);got={blob,url:URL.createObjectURL(blob)}}catch(e){got={why:(e as Error).message}}
  // Another metal was chosen, or the page closed, while it was drawn: this one is let go.
  if(metalOf===tone&&!gone)drawn={...drawn,[d.id]:got};else if('url' in got)URL.revokeObjectURL(got.url);
  drawing=''}
 const letGo=()=>{for(const d of Object.values(drawn))if('url' in d)URL.revokeObjectURL(d.url)};
 function recolour(v:string){if(v===tone)return;letGo();tone=v as CadTone;drawn={}}
 const picture=(id:string)=>{const d=drawn[id];return d&&'url' in d?d:undefined};
 let keepable=$derived(picks.flatMap(p=>{const d=designById.get(p.id);return d?.canChange&&bare(d)&&picture(d.id)?[d]:[]}));
 let anyDrawn=$derived(picks.some(p=>picture(p.id)));
 let keeping=$state(false);
 async function keep(list:StorageItem[]){keeping=true;let n=0;
  try{for(const d of list){const p=picture(d.id);if(!p)continue;
    const image=await store.addImage(new File([p.blob],`${designName(d)}.jpg`,{type:'image/jpeg'}),'cad');
    const specs={...d.specs,images:[image]};await api(`/storage/${d.id}`,'PATCH',{specs});
    designs=designs.map(x=>x.id===d.id?{...x,specs}:x);n++}
   toast.success(n===1?'The picture is kept with the design':`${n} pictures are kept with their designs`)}
  catch(e){toast.error((e as Error).message)}finally{keeping=false}}

 // ---------- how it looks ----------
 // What a card can say; the design ones stand on CAD designs alone.
 const lines=[['code','Code'],['category','Category'],['touch','Touch'],['ranges','Weight and size ranges'],['stock','Weight in stock'],['rate','Sale rate'],['wastage','Sale wastage'],['hsn','HSN'],['weight','Design weight'],['size','Design size'],['stones','Diamonds and stones'],['notes','Notes']] as const;
 const forDesigns=['weight','size','stones'];
 const start={look:{style:'cards',photos:0,title:'',subtitle:'',paper:'A4',wide:false,per:6,accent:'',cover:true,fill:true,contact:true} as BrochureLook,show:['code','category','touch','ranges','weight','size','stones'] as string[],by:'category'};
 const last=saved<Partial<typeof start>>('annex:brochure',{});
 let look=$state<BrochureLook>({...start.look,...last.look});let show=$state<string[]>(last.show??start.show);let by=$state(last.by??start.by);
 $effect(()=>save('annex:brochure',{look,show,by}));
 const styles:[BrochureStyle,string,string,typeof BookImage][]=[['cards','Cards','Photo above the details',LayoutGrid],['list','List','Photo beside the details',LayoutList],['photos','Gallery','Photos with the name and code',Images],['table','Price list','A line each, a column a detail',Table2]];
 // How many to a page each style offers: a price list's lines are low, so it takes more.
 let pers=$derived(look.style==='table'?[6,9,12,20]:[1,2,4,6,9,12]);
 function restyle(v:BrochureStyle){look.style=v;if(!pers.includes(look.per))look.per=v==='table'?12:6}
 // How many photos of an item this look shows, as brochure.ts photosShown.
 let photosShow=$derived(look.style==='table'?1:look.photos||(look.per<=2?5:1));
 let anyDesign=$derived(picks.some(p=>p.kind==='design'));let anyProduct=$derived(picks.some(p=>p.kind==='product'));
 let shownLines=$derived(lines.filter(([k])=>forDesigns.includes(k)?anyDesign:k==='code'||k==='category'||k==='notes'||anyProduct||!anyDesign));

 // ---------- the cards ----------
 const stocksIn=(p:ERPRecord,groups:RangeGroup[])=>(p.stocks??[]).filter(s=>held(s)&&(!groups.length||groups.some(g=>inGroupRange(company.rangeGroups??[],g,s.touchBps))));
 const facts=(rows:[string,string,string][])=>rows.filter(([k,,v])=>v&&show.includes(k)&&(k!=='category'||by!=='category')).map(([,label,v]):[string,string]=>[label,v]);
 const others='Other products',cadHead='CAD designs';
 function productCard(p:ERPRecord,groups:RangeGroup[],section:string):BrochureItem{
  const stocks=stocksIn(p,groups),touches=[...new Set(stocks.map(s=>s.touchBps))].filter(t=>t>0).sort((a,b)=>a-b),range=groups.length===1?groupRange(company.rangeGroups??[],groups[0]):null;
  // Many touches are said as their span; none in stock, as the group's range.
  const touch=touches.length>6?`${percent(touches[0])} – ${percent(touches[touches.length-1])}`:touches.length?touches.map(t=>percent(t)).join(', '):range?rangeLabel(range):p.purity;
  const ranges=(p.weightRanges??[]).map(w=>weightRangeText(w,p.rangeType).replace(' – ∞',' and above')).join('\n');
  return {id:`${p.id}/${groups.map(g=>g.id).join('+')}`,title:p.name,section,notes:show.includes('notes')?p.notes??'':'',photos:(p.images??[]).slice(0,5).map(i=>imageSrc(i)),
   facts:facts([['code','Code',p.code],['category','Category',p.category],['touch','Touch',touch],['ranges',p.rangeType==='size_to_weights'?'Sizes':'Weight',ranges],['stock','In stock',stocks.length?qtyLabel(stocks.reduce((n,s)=>n+s.weightMg,0),piecesOf(stocks)):''],['rate','Rate',p.saleRatePaise?`${money(p.saleRatePaise)} / ${countsPieces(settingsOf(company),p.metal)?'pc':'g'}`:''],['wastage','Wastage',p.saleWastageBps?percent(p.saleWastageBps):''],['hsn','HSN',p.hsn]])};
 }
 function designCard(d:StorageItem):BrochureItem{
  const s=d.specs,own=picture(d.id);
  return {id:d.id,title:designName(d),section:by==='category'?s?.category?.trim()||cadHead:by==='range'?cadHead:'',notes:show.includes('notes')?s?.notes??'':'',photos:s?.images?.length?s.images.slice(0,5).map(i=>imageSrc(i)):isPicture(d)?[fileUrl(d,{inline:true})]:own?[own.blob]:[],
   facts:facts([['code','Code',s?.code??''],['category','Category',s?.category??''],['weight','Weight',s?.weightMg?grams(s.weightMg):''],['size','Size',sizeText(s)],['stones','Stones',stonesTotal(s)]])};
 }
 // Grouped by range a product stands under each group it came from (or, added another way, each it holds stock in), with that
 // range's touches; otherwise once, with the touches of all of them.
 let cards=$derived.by<BrochureItem[]>(()=>{
  const out=picks.flatMap(p=>plain(p).map(c=>edited(c,p)));
  const end=(s:string)=>s===cadHead?2:s===others?1:0;
  return by==='range'?out.sort((a,b)=>end(a.section)-end(b.section)||a.section.localeCompare(b.section,undefined,{numeric:true})):out;
 });
 // What the brochure says of one before any change made here for it: more than one card when it stands under several ranges.
 function plain(p:Pick):BrochureItem[]{
  const all=company.rangeGroups??[];
  if(p.kind==='design'){const d=designById.get(p.id);return d?[designCard(d)]:[]}
  const r=products.get(p.id);if(!r)return [];
  const from=p.groups.includes('')?[]:all.filter(g=>p.groups.includes(g.id));
  if(by!=='range')return [productCard(r,from,by==='category'?r.category?.trim()||others:'')];
  let at=from;
  if(!at.length){const mine=rangesOf(company,r.id,r.metal as Metal),holding=mine.filter(g=>stocksIn(r,[g]).length);at=holding.length?holding:mine.slice(0,1)}
  return at.length?at.map(g=>productCard(r,[g],[groupPath(all,g),groupRange(all,g)?rangeLabel(groupRange(all,g)!):''].filter(Boolean).join(' · '))):[productCard(r,[],others)];
 }
 const imagesOf=(p:Pick)=>(p.kind==='product'?products.get(p.id)?.images:designById.get(p.id)?.specs?.images)??[];
 // The changes made for the brochure (BrochureEdit.svelte) over the record's own words. Photos chosen but deleted since are passed over.
 function edited(c:BrochureItem,p:Pick):BrochureItem{
  const e=p.edit;if(!e)return c;
  const own=imagesOf(p),chosen=(e.photos??[]).filter(i=>own.includes(i));
  return {...c,title:e.title||c.title,notes:e.notes??c.notes,photos:e.photos&&(chosen.length||!e.photos.length)?chosen.slice(0,5).map(i=>imageSrc(i)):c.photos,
   facts:[...c.facts.flatMap(([label,v]):[string,string][]=>{const say=e.facts?.[label];return say===undefined?[[label,v]]:say?[[label,say]]:[]}),...(e.more??[])]};
 }
 // The dynamic link this brochure is joined to (BrochureLinks.svelte), on this device, and what the link keeps of it.
 const linkKey=untrack(()=>`annex:brochure:link:${store.company.id}`);let linkId=$state(saved<string>(linkKey,''));let linkToken=$state('');
 $effect(()=>save(linkKey,linkId));$effect(()=>{if(!linkId)linkToken=''});
 let body=$derived<BrochureBody>({picks:picks.map(({kind,id,groups,edit})=>({kind,id,groups,...(edit?{edit}:{})})),look:{...look},show:[...show],by});
 // A link's brochure comes onto the page in place of the one there, which one press brings back.
 function openLink(l:BrochureLink){
  const was={picks,look:{...look},show:[...show],by,linkId};
  const put=(b:BrochureBody,id:string)=>{picks=b.picks;look={...start.look,...b.look};show=[...b.show];by=b.by;linkId=id};
  put(l,l.id);toast.success('Changes you make now go to the link',was.picks.length?{duration:10000,action:{label:'Undo',onClick:()=>put(was,was.linkId)}}:undefined);
 }
 let editing=$state.raw<Pick|null>(null);let editingItem=$derived(editing?plain(editing)[0]:undefined);
 function saveEdit(edit:BrochureEdit|undefined){const id=editing?.id;picks=picks.map(p=>p.id===id?{kind:p.kind,id:p.id,groups:p.groups,...(edit?{edit}:{})}:p);editing=null}
 // The PDF's letters are English ones; names typed in Hindi or Gujarati would come out blank.
 let foreign=$derived(/[\u0900-\u0aff]/.test([look.title,look.subtitle,...cards.map(c=>c.title)].join()));
 let noPhoto=$derived(cards.filter(c=>!c.photos.length).length);

 // ---------- making it ----------
 let making=$state<{done:number;total:number}|null>(null);let stopped=false;let gone=false;let forget=()=>{};
 let preview=$state<{url:string;of:string}|null>(null);
 // Phones that cannot show a PDF in a page download it instead.
 const viewer=navigator.pdfViewerEnabled!==false;
 let signature=$derived(JSON.stringify([look,linkToken,cards.map(c=>({...c,photos:c.photos.map(p=>typeof p==='string'?p:`${tone}${p.size}`)}))]));
 async function make(use:'preview'|'save'|'print'){
  if(making||!cards.length)return;
  stopped=false;making={done:0,total:0};const of=signature,list=cards,how:BrochureLook={...look,...(linkToken?{link:brochureUrl(linkToken)}:{})};
  try{
   const b=await import('$lib/brochure');forget=b.forgetPhotos;
   await b.loadPhotos(list,how,(done,total)=>{if(making)making={done,total}},()=>stopped);
   if(stopped)return;
   const {document:doc,filename}=await b.buildBrochure(list,how,company);
   if(gone)return;
   if(use==='save')savePDF(doc, filename);else if(use==='print')printInBrowser(doc,filename);
   else{if(preview)URL.revokeObjectURL(preview.url);preview={url:URL.createObjectURL(doc.output('blob')),of}}
  }catch(e){toast.error((e as Error).message)}finally{making=null}
 }
 // Products ticked on the Products page, or designs in the CAD Designer, come along with the visit.
 untrack(()=>{const {ids,designs:drawnUp}=brochurePicks;brochurePicks.ids=[];brochurePicks.designs=[];if(ids.length||drawnUp.length)add([...ids.map((id):Pick=>({kind:'product',id,groups:['']})),...drawnUp.map((id):Pick=>({kind:'design',id,groups:[]}))])});
 onDestroy(()=>{gone=true;stopped=true;letGo();forget();if(preview)URL.revokeObjectURL(preview.url)});

 let listLimit=$state(was?.listLimit??20);
 $effect(()=>memory.keep({tab,way,withPhoto,inStock,query,limit,designQuery,designCategory,designLimit,listLimit}));
 const thumbOf=(p:Pick)=>{const main=p.edit?.photos?.find(i=>imagesOf(p).includes(i));if(main)return imageSrc(main,true);if(p.kind==='product'){const i=products.get(p.id)?.images?.[0];return i?imageSrc(i,true):''}const d=designById.get(p.id);return d?designThumb(d):''};
 const designThumb=(d:StorageItem)=>d.specs?.images?.length?imageSrc(d.specs.images[0],true):isPicture(d)&&d.hasThumb?fileUrl(d,{inline:true,quality:'low'}):picture(d.id)?.url??'';
 const nameOf=(p:Pick)=>p.kind==='product'?products.get(p.id)?.name:designById.get(p.id)&&designName(designById.get(p.id)!);
 const aboutOf=(p:Pick)=>p.kind==='product'?[products.get(p.id)?.code,products.get(p.id)?.category].filter(Boolean).join(' · '):[designById.get(p.id)?.specs?.code,designById.get(p.id)?.specs?.category].filter(Boolean).join(' · ');
 // Why a design of the brochure has no picture; '' when it has one or one is being drawn.
 const pictureless=(p:Pick)=>{const d=p.kind==='design'?designById.get(p.id):undefined;if(!d||!bare(d))return '';const got=drawn[d.id];return got&&'why' in got?got.why:cadProblem(d)};
 // What was deleted since leaves the list; designs are only known once they are read.
 let listed=$derived(picks.filter(p=>p.kind==='product'?products.has(p.id):designById.has(p.id)));
</script>

{#snippet thumb(src:string)}{#if src}<img {src} alt="" loading="lazy" decoding="async" class="size-11 shrink-0 rounded-md border bg-white object-cover"/>{:else}<span class="grid size-11 shrink-0 place-items-center rounded-md border bg-muted text-muted-foreground"><BookImage class="size-4"/></span>{/if}{/snippet}

{#snippet addButton(p:Pick,name:string)}{#if has.has(p.id)}<Button size="sm" variant="ghost" aria-label={`Take ${name} out`} onclick={()=>drop(p.id)}><Check data-icon="inline-start"/>Added</Button>{:else}<Button size="sm" variant="outline" aria-label={`Add ${name}`} onclick={()=>add([p])}><Plus data-icon="inline-start"/>Add</Button>{/if}{/snippet}

<div class="grid gap-4">
 <div class="flex flex-wrap items-center gap-3 rounded-2xl border bg-white p-4"><span class="grid size-10 shrink-0 place-items-center rounded-lg bg-black text-white"><BookImage class="size-5"/></span><div class="min-w-0 flex-1"><h2 class="text-lg font-semibold">PDF Maker</h2><p class="label">A brochure of your products and CAD designs, with their photos and details, to send or print.</p></div></div>

 <div class="grid items-start gap-4 lg:grid-cols-2">
  <!-- What goes in -->
  <div class="grid min-w-0 gap-4">
   <section class="grid min-w-0 gap-3 rounded-2xl border bg-white p-4">
    <h3 class="font-semibold">Add to the brochure</h3>
    {#if mayProducts}<Tabs.Root bind:value={tab}><Tabs.List class="w-full"><Tabs.Trigger value="products" class="flex-1">Products</Tabs.Trigger><Tabs.Trigger value="designs" class="flex-1">CAD designs</Tabs.Trigger></Tabs.List></Tabs.Root>{/if}
    {#if tab==='products'}
     <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
      <ToggleGroup.Root type="single" variant="outline" size="sm" value={way} onValueChange={v=>{if(v)way=v as typeof way}} aria-label="How to choose products"><ToggleGroup.Item value="category">By category</ToggleGroup.Item><ToggleGroup.Item value="range">By range</ToggleGroup.Item><ToggleGroup.Item value="one">One by one</ToggleGroup.Item></ToggleGroup.Root>
      <label class="flex items-center gap-2 text-sm"><Switch size="sm" bind:checked={withPhoto}/>With a photo</label>
      <label class="flex items-center gap-2 text-sm"><Switch size="sm" bind:checked={inStock}/>In stock</label>
     </div>
     {#if !here.length}<p class="label rounded-md border border-dashed px-3 py-8 text-center">No products yet</p>
     {:else if way==='category'}
      <div class="grid max-h-80 gap-0.5 overflow-y-auto rounded-md border p-1.5">{#each categories as [name,list] (name)}<label class="flex items-center gap-2.5 rounded px-2 py-1.5 hover:bg-muted"><Checkbox checked={ticked.includes(name)} onCheckedChange={v=>ticked=flip(ticked,[name],!!v)}/>{#if name}<span class="min-w-0 flex-1 truncate" translate="no">{name}</span>{:else}<span class="min-w-0 flex-1">No category</span>{/if}<span class="label text-xs tabular-nums">{list.length}</span></label>{:else}<p class="label px-2 py-6 text-center">No product matches</p>{/each}</div>
      <div class="flex flex-wrap gap-2"><Button disabled={!fromCategories.length} onclick={addCategories}><Plus data-icon="inline-start"/>Add products ({fromCategories.length})</Button><Button variant="ghost" onclick={()=>ticked=ticked.length===categories.length?[]:categories.map(c=>c[0])}>{ticked.length===categories.length&&ticked.length?'Untick all':'Tick all'}</Button></div>
     {:else if way==='range'}
      {#if views.length}
       <div class="grid max-h-80 gap-0.5 overflow-y-auto rounded-md border p-1.5">{#each views as v (v.group.id)}<label class="flex items-center gap-2.5 rounded px-2 py-1.5 hover:bg-muted" style:padding-left={`${0.5+v.depth*1.25}rem`}><Checkbox checked={tickedGroups.includes(v.group.id)} onCheckedChange={on=>tickedGroups=flip(tickedGroups,family(v),!!on)}/><span class="min-w-0 flex-1"><span class="block truncate" translate="no">{v.group.name}</span><span class="label block text-xs">{groupRangeLabel(company.rangeGroups??[],v.group)}</span></span><span class="label text-xs tabular-nums">{v.members.filter(fits).length}</span></label>{/each}</div>
       <Button class="justify-self-start" disabled={!groupCount} onclick={addGroups}><Plus data-icon="inline-start"/>Add products ({groupCount})</Button>
      {:else}<p class="label rounded-md border border-dashed px-3 py-8 text-center">No range groups yet. <a class="underline" href="/products?tab=range">Make them on the Products page</a></p>{/if}
     {:else}
      <label class="relative"><Search class="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"/><Input class="pl-8" type="search" placeholder="Search name, code or category" aria-label="Search products" bind:value={query}/></label>
      <ul class="grid max-h-96 gap-0.5 overflow-y-auto rounded-md border p-1.5">{#each found.slice(0,limit) as p (p.id)}<li class="flex min-w-0 items-center gap-2.5 rounded px-1.5 py-1">{@render thumb(p.images?.[0]?imageSrc(p.images[0],true):'')}<span class="min-w-0 flex-1" translate="no"><span class="block truncate text-sm font-medium">{p.name}</span><span class="label block truncate text-xs">{[p.code,p.category].filter(Boolean).join(' · ')}</span></span>{@render addButton({kind:'product',id:p.id,groups:['']},p.name)}</li>{:else}<li class="label px-2 py-6 text-center">No product matches</li>{/each}
       {#if found.length>limit}<li class="grid"><Button variant="ghost" size="sm" onclick={()=>limit+=48}>Show more ({found.length-limit})</Button></li>{/if}</ul>
     {/if}
    {:else}
     {#if designsFailed}<div class="grid justify-items-center gap-2 rounded-md border border-dashed px-3 py-8 text-center"><p>{designsFailed}</p><Button size="sm" variant="outline" onclick={()=>void loadDesigns()}>Try again</Button></div>
     {:else if !designsReady}<p class="label px-3 py-8 text-center">Loading…</p>
     {:else if !designs.length}<div class="grid justify-items-center gap-2 rounded-md border border-dashed px-3 py-8 text-center"><DraftingCompass class="size-7 text-muted-foreground"/><p class="label">No designs yet. Upload them in the CAD Designer.</p><Button size="sm" variant="outline" href="/cad">Open CAD Designer</Button></div>
     {:else}
      <p class="label text-sm">A design without a picture gets one drawn from its own 3D file.</p>
      <div class="flex flex-wrap gap-2"><label class="relative min-w-40 flex-1"><Search class="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"/><Input class="pl-8" type="search" placeholder="Search name, code or category" aria-label="Search the designs" bind:value={designQuery}/></label>
       {#if designCategories.length}<NativeSelect class="w-auto" aria-label="Category" bind:value={designCategory}><option value="">All categories</option>{#each designCategories as c (c)}<option value={c}>{c}</option>{/each}</NativeSelect>{/if}</div>
      <ul class="grid max-h-96 gap-0.5 overflow-y-auto rounded-md border p-1.5">{#each foundDesigns.slice(0,designLimit) as d (d.id)}<li class="flex min-w-0 items-center gap-2.5 rounded px-1.5 py-1">{@render thumb(designThumb(d))}<span class="min-w-0 flex-1" translate="no"><span class="block truncate text-sm font-medium">{d.name}</span><span class="label block truncate text-xs">{[d.specs?.code,d.specs?.category].filter(Boolean).join(' · ')}</span></span>{@render addButton({kind:'design',id:d.id,groups:[]},d.name)}</li>{:else}<li class="label px-2 py-6 text-center">No design matches</li>{/each}
       {#if foundDesigns.length>designLimit}<li class="grid"><Button variant="ghost" size="sm" onclick={()=>designLimit+=48}>Show more ({foundDesigns.length-designLimit})</Button></li>{/if}</ul>
      <Button class="justify-self-start" disabled={!foundDesigns.length} onclick={()=>add(foundDesigns.map((d):Pick=>({kind:'design',id:d.id,groups:[]})))}><Plus data-icon="inline-start"/>Add designs ({foundDesigns.length})</Button>
     {/if}
    {/if}
   </section>

   <section class="grid min-w-0 gap-3 rounded-2xl border bg-white p-4">
    <div class="flex flex-wrap items-center justify-between gap-2"><h3 class="font-semibold">In the brochure ({listed.length})</h3>{#if picks.length}<Button variant="ghost" size="sm" onclick={()=>{linkId='';picks=[]}}><Trash2 data-icon="inline-start"/>Clear</Button>{/if}</div>
    {#if anyDrawn||waiting.length||drawing}<div class="grid gap-2 rounded-md bg-muted/50 p-3 text-sm">
      <div class="flex flex-wrap items-center justify-between gap-2"><span>{waiting.length||drawing?`Drawing the CAD pictures: ${Math.max(1,waiting.length)} left`:'The CAD pictures are drawn'}</span><NativeSelect class="w-auto" aria-label="Metal of the drawn pictures" value={tone} onchange={e=>recolour(e.currentTarget.value)}>{#each Object.entries(cadTones) as [k,t] (k)}<option value={k}>{t.label}</option>{/each}</NativeSelect></div>
      {#if keepable.length&&!waiting.length}<Button class="justify-self-start" size="sm" variant="outline" disabled={keeping} onclick={()=>void keep(keepable)}><Save data-icon="inline-start"/>Keep them as the designs’ pictures ({keepable.length})</Button>{/if}
     </div>{/if}
    {#if listed.length}<ul class="grid gap-1">{#each listed.slice(0,listLimit) as p,i (p.id)}{const why=$derived(pictureless(p))}{const own=$derived(picture(p.id))}<li class="flex min-w-0 items-center gap-2.5 rounded-md border p-1.5">
      <button type="button" class="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 text-left" title="Change its text and photos" onclick={()=>editing=p}>{@render thumb(thumbOf(p))}
      <span class="min-w-0 flex-1"><span class="flex min-w-0 items-center gap-1.5"><span class="truncate text-sm font-medium" translate="no">{p.edit?.title||nameOf(p)}</span>{#if p.edit}<span class="bg-muted shrink-0 rounded px-1.5 text-[11px]">Edited</span>{/if}</span><span class="label block truncate text-xs" translate="no">{aboutOf(p)}</span>{#if why}<span class="block text-xs text-amber-700">{why}</span>{:else if drawing===p.id}<span class="label block text-xs">Drawing its picture…</span>{/if}</span></button>
      <div class="flex shrink-0 items-center"><Button variant="ghost" size="icon-sm" class="max-sm:hidden" aria-label={`Edit ${nameOf(p)}`} title="Edit its text and photos" onclick={()=>editing=p}><Pencil/></Button>
      {#if own}<Button variant="ghost" size="icon-sm" href={own.url} download={`${nameOf(p)}.jpg`} aria-label="Save the drawn picture" title="Save the drawn picture"><ImageDown/></Button>{/if}
      <Button variant="ghost" size="icon-sm" disabled={!i} aria-label={`Move ${nameOf(p)} up`} onclick={()=>move(p.id,-1)}><ArrowUp/></Button>
      <Button variant="ghost" size="icon-sm" disabled={i===listed.length-1} aria-label={`Move ${nameOf(p)} down`} onclick={()=>move(p.id,1)}><ArrowDown/></Button>
      <Button variant="ghost" size="icon-sm" aria-label={`Take ${nameOf(p)} out`} onclick={()=>drop(p.id)}><X/></Button></div>
     </li>{/each}</ul>
     {#if listed.length>listLimit}<Button variant="outline" size="sm" class="justify-self-center" onclick={()=>listLimit+=50}>Show more ({listed.length-listLimit})</Button>{/if}
    {:else}<p class="label rounded-md border border-dashed px-3 py-8 text-center">Nothing yet. Add products by category or range, or CAD designs.</p>{/if}
   </section>
  </div>

  <!-- How it looks, and making it -->
  <div class="grid min-w-0 gap-4">
   <section class="@container grid min-w-0 gap-3 rounded-2xl border bg-white p-4">
    <h3 class="font-semibold">How it looks</h3>
    <div class="grid grid-cols-2 gap-2 @lg:grid-cols-4" role="radiogroup" aria-label="Style">{#each styles as [v,name,about,Icon] (v)}<button type="button" role="radio" aria-checked={look.style===v} onclick={()=>restyle(v)} class={['grid cursor-pointer gap-1 rounded-md border p-2.5 text-left transition-colors',look.style===v?'border-foreground bg-muted':'hover:bg-muted/50']}><Icon class="size-4"/><span class="text-sm font-medium">{name}</span><span class="label text-xs leading-snug">{about}</span></button>{/each}</div>
    <div class="grid gap-3 @md:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Title</span><Input bind:value={look.title} maxlength={80} placeholder="Product brochure"/></label>
     <label class="grid gap-1.5"><span class="label">Line under the title (optional)</span><Input bind:value={look.subtitle} maxlength={160}/></label>
     <label class="grid gap-1.5"><span class="label">Paper</span><NativeSelect class="w-full" bind:value={look.paper}><option value="A4">A4</option><option value="A5">A5</option></NativeSelect></label>
     <label class="grid gap-1.5"><span class="label">Page</span><NativeSelect class="w-full" value={look.wide?'wide':'tall'} onchange={e=>look.wide=e.currentTarget.value==='wide'}><option value="tall">Portrait</option><option value="wide">Landscape</option></NativeSelect></label>
     <label class="grid gap-1.5"><span class="label">On each page</span><NativeSelect class="w-full" value={String(look.per)} onchange={e=>look.per=Number(e.currentTarget.value)}>{#each pers as n (n)}<option value={String(n)}>{n}</option>{/each}</NativeSelect></label>
     {#if look.style!=='table'}<label class="grid gap-1.5"><span class="label">Photos of each</span><NativeSelect class="w-full" value={String(look.photos)} onchange={e=>look.photos=Number(e.currentTarget.value)}><option value="0">As many as there is room for</option><option value="1">The main photo only</option><option value="3">Up to 3</option><option value="5">Up to 5</option></NativeSelect></label>{/if}
     <label class="grid gap-1.5"><span class="label">Under headings</span><NativeSelect class="w-full" bind:value={by}><option value="">No headings</option><option value="category">By category</option><option value="range">By range group</option></NativeSelect></label>
     <label class="grid gap-1.5"><span class="label">Colour</span><NativeSelect class="w-full" value={look.accent} onchange={e=>look.accent=e.currentTarget.value as PrintAccent}>{#each Object.entries(printAccents) as [k,a] (k)}<option value={k}>{a.label}</option>{/each}</NativeSelect></label>
    </div>
    <div class="flex flex-wrap gap-x-5 gap-y-2.5 text-sm">
     <label class="flex items-center gap-2"><Switch size="sm" bind:checked={look.cover}/>Cover page</label>
     <label class="flex items-center gap-2"><Switch size="sm" bind:checked={look.fill}/>Photos fill their frame</label>
     <label class="flex items-center gap-2"><Switch size="sm" bind:checked={look.contact}/>Your phone, email and city</label>
    </div>
    <fieldset class="grid gap-2"><legend class="label mb-2">Details of each{#if look.style==='photos'} (a gallery says the name and code alone){/if}</legend><div class="grid grid-cols-2 gap-2 text-sm">{#each shownLines as [k,label] (k)}<label class="flex items-center gap-2"><Checkbox checked={show.includes(k)} onCheckedChange={v=>show=flip(show,[k],!!v)}/>{label}</label>{/each}</div></fieldset>
    {#if foreign}<p class="text-sm text-amber-700">The PDF prints English letters only. Text in Hindi or Gujarati comes out blank.</p>{/if}
   </section>

   <section class="grid min-w-0 gap-3 rounded-2xl border bg-white p-4">
    <div class="flex flex-wrap gap-2">
     {#if viewer}<Button variant="outline" disabled={!cards.length||!!making||!!waiting.length} onclick={()=>void make('preview')}><Eye data-icon="inline-start"/>Preview</Button>{/if}
     <Button disabled={!cards.length||!!making||!!waiting.length} onclick={()=>void make('save')}><Download data-icon="inline-start"/>Download PDF</Button>
     {#if viewer}<Button variant="outline" disabled={!cards.length||!!making||!!waiting.length} onclick={()=>void make('print')}><Printer data-icon="inline-start"/>Print</Button>{/if}
    </div>
    {#if making}<div class="grid gap-1.5"><div class="flex items-center justify-between gap-2"><span class="label text-sm">{making.total?`Reading photos: ${making.done} of ${making.total}`:'Preparing…'}</span><Button size="sm" variant="ghost" onclick={()=>stopped=true}>Stop</Button></div><Progress value={making.done} max={making.total||1}/></div>
    {:else if noPhoto}<p class="label text-sm">{noPhoto===1?'1 has no photo: its initials stand in its place.':`${noPhoto} have no photo: their initials stand in its place.`}</p>{/if}
    {#if preview}{#if preview.of!==signature}<p class="text-sm text-amber-700">You changed something since this preview. Preview it again to see it.</p>{/if}<iframe src={preview.url} title="Brochure preview" class="h-[75vh] w-full rounded-md border"></iframe>
    {:else if viewer&&!making}<p class="label rounded-md border border-dashed px-3 py-12 text-center">The preview shows here.</p>{/if}
   </section>

   {#if mayLink}<BrochureLinks {store} {body} bind:linkId bind:token={linkToken} undrawn={picks.filter(p=>picture(p.id)).length} onopen={openLink}/>{/if}
  </div>
 </div>
</div>

{#if editing&&editingItem}{#key editing.id}<EditItem item={editingItem} images={imagesOf(editing)} edit={editing.edit} most={photosShow} onsave={saveEdit} onclose={()=>editing=null}/>{/key}{/if}
