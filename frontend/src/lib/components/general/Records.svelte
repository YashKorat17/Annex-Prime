<!-- An invoice with samples out at purity places, whose purity, stock and rack may still change. -->
{#snippet touchMark(r:ERPRecord)}{#if r.kind==='invoices'&&r.touchWait}<a class="relative z-10 mt-1 inline-flex w-fit items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 text-[11px] font-medium whitespace-nowrap text-amber-800" href={`/purity?invoice=${r.id}`} title={r.afterTouch?'Confirmed by itself once its purity comes':'Samples out for purity'}><FlaskConical class="size-3"/>{r.afterTouch?'After purity':'Out for purity'}</a>{/if}{/snippet}
<script lang="ts">
 import { rateUnits, workShown } from '$lib/rateunit.svelte';
 import { fit } from '$lib/fit';
 import { untrack } from 'svelte';
 import { shown as look } from '$lib/shown.svelte';
 import { Answer, askPage, everyRow, firstPage, pageAhead, type PageReply, type WorksView } from '$lib/listpages.svelte';
 import * as Table from '$lib/components/ui/table';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Search, Download, Plus, Printer, Eye, Pencil, Trash2, FileStack, BookOpen, ClipboardCheck, Layers, Store, Hammer, ReceiptText, ArrowRight, Globe, TrendingUp, ArrowRightLeft, PackagePlus, BookImage, FlaskConical } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { printRackSheets, getLabelSize } from '$lib/labels';
 import { recordMenu } from '$lib/rowmenu';
 import { brochurePicks } from '$lib/brochurepicks';
 import { pageMemory, route } from '$lib/router.svelte';
 import TableMenu from './TableMenu.svelte';
 import ExpenseMonths, { flowRange, monthName, yearName, yearOf } from './ExpenseMonths.svelte';
 import PageSkeleton from './PageSkeleton.svelte';

 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Dialog from '$lib/components/ui/dialog';
 import Status from './Status.svelte';
 import OnHold from './OnHold.svelte';
 import { rowButton, viewIcon, editIcon, deleteIcon, printIcon } from './RowButtons.svelte';
 import MetalStatement from '../commodities/MetalStatement.svelte';
 import MetalStockBook from '../commodities/MetalStockBook.svelte';
 import ProductBulkEdit from './ProductBulkEdit.svelte';
 import CatalogEdit from './CatalogEdit.svelte';
 import GroupForm from './GroupForm.svelte';
 import GroupList from './GroupList.svelte';
 import RangeGroups from './RangeGroups.svelte';
 import LowStock from './LowStock.svelte';
 import Settlements from './Settlements.svelte';
 import CreditScore from './CreditScore.svelte';
 import WorkTemplates from './WorkTemplates.svelte';
 import WorksBoard from './WorksBoard.svelte';
 import PaySlips from './PaySlips.svelte';
 import OrderConvert from './OrderConvert.svelte';
 import Owed from './Owed.svelte';
 import RackRefills from './RackRefills.svelte';
 import Categories from './Categories.svelte';
 import { gramRatePaise, wageWeight, faintScores, searchScore, limitRoom, limitState, limitUses, money, grams, percent, dateLabel, stockTotal, isLow, isLowRack, rackLimit, settingsOf, inGroup, imageSrc, canWrite, statusLabels, owed, fineOf, inMetal, invoiceTypes, taxLabel, paymentParts, docFine, kindLabels, kindPath, canEdit, canDelete, isAffiliate, isSelfEmployee, editLock, deleteLock, isPosted, workDetail, workLabel, creditScore, amountOf, isImitation, piecesOf, qtyLabel, categoryColor, today, type BulkEdit, type ERPRecord, kinds, type Kind, type Company, type Metal } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { payState } from '$lib/algorithms';
 import { viewImages } from '$lib/imageview.svelte';
 import { downloading, saveFile, withPDF } from '$lib/waiting.svelte';
 // records are those of the metal the app works in (plus customers, expenses and work, which belong to none); a customer shows that metal's balance.
 let {kind, records, company, metal, writable, search, remove, removeMany, bulkEdit, store, settleable}: {kind:Kind;records:ERPRecord[];company:Company;metal:Metal;writable:boolean;search:(q:string)=>Promise<ERPRecord[]>;remove:(r:ERPRecord)=>Promise<void>;removeMany:(rows:ERPRecord[],gone:(r:ERPRecord)=>void)=>Promise<{message:string}>;bulkEdit:(edit:BulkEdit,kind:Kind)=>Promise<{message:string}>;store:WorkspaceStore;settleable:boolean}=$props();
 let label=$derived(kindLabels[kind].many.toLowerCase());

 // 15 rows a page, as every list API sends by default.
 const size=15;
 // Come back to (Back), the list stands as it was left: what was searched for, its tabs and filters, its page and its ticks.
 const memory=pageMemory<{query:string;filter:string;page:number;chosen:string[];held:Record<string,ERPRecord>;board:WorksView;orderSide:string;orderProgress:string;listView:string;custSort:'fine'|'name';invoiceStage:string;catTab:string;flowMonth:string;flowYear:number;period:Period;from:string;to:string}>('records'),was=memory.was;
 let query=$state(was?.query??'');let filter=$state(was?.filter??'all');let page=$state(was?.page??1);let found=$state<ERPRecord[]|null>(null);let searchError=$state('');let chosen=$state<string[]>(was?.chosen??[]);
 let deleting=$state<ERPRecord|null>(null);let deleteBusy=$state(false);
 // Orders come in two: Received, customers' orders (those a shopping link brought carry a Link order tag), and Sent, the
 // company's purchase orders and the orders it placed on other businesses' shops. ?tab=sent opens Sent.
 let orderSide=$state(was?.orderSide??(route.query.get('tab')==='sent'?'sent':'received'));
 // Orders also split by progress: Unfinished (open, in progress, ready, or part invoiced) and Completed (done or fully
 // invoiced); All shows cancelled ones too. ?progress=completed opens Completed.
 const orderDone=(x:ERPRecord)=>x.status==='completed'||!!x.convertedId;
 const progressOf=(x:ERPRecord)=>orderDone(x)?'completed':x.status==='cancelled'?'cancelled':'unfinished';
 let orderProgress=$state(was?.orderProgress??(['completed','all'].includes(route.query.get('progress')??'')?route.query.get('progress')!:'unfinished'));
 let sideAll=$derived(records.filter(x=>x.kind===kind&&(kind!=='orders'||(orderSide==='sent')===(x.type==='purchase'))));
 let progressCounts=$derived(kind==='orders'?sideAll.reduce((n,x)=>{n[progressOf(x)]=(n[progressOf(x)]??0)+1;return n},{} as Record<string,number>):{});
 // Racks list one by one (Single) or under their rack groups (Group wise). Products list one by one, in their range groups (groups of
 // products with a touch range or none, nesting; they replaced the products' own groups) or by low stock, group by group, with AI
 // priorities and ordering. ?tab=range opens Range groups (a product page links there), ?tab=low Low stock.
 // v1.90: racks have a tab each for the low ones, for refills from temporary racks and for stock on no rack; the last two stood
 // above every rack list before. ?tab=low, refill or loose opens one.
 const openTabs=untrack(()=>kind==='racks'?['group','low','refill','loose']:['range','low']);
 let listView=$state(was?.listView??(openTabs.includes(route.query.get('tab')??'')?route.query.get('tab')!:'single'));let grouped=$derived(kind==='products'||kind==='racks');
 // The low racks alone; and the two tabs that are not a list of racks (RackRefills draws them).
 let lowTab=$derived(kind==='racks'&&listView==='low');let rackWork=$derived(kind==='racks'&&(listView==='refill'||listView==='loose'));
 // v1.68: Invoices, Customers, Products and Payments list from the server, one page at a time (Rust /page): the tab, filter,
 // dates and search go with the request; the reply is the page's rows, their total and the tabs' counts, with what the app
 // used to work out from other lists (an invoice's paid state, a customer's credit score, the racks holding a product). Racks,
 // Employees, Works and Work payments do so too. The other lists, the racks' groups and the products' range and low views, work from
 // lists in memory as before (store.need loads them).
 const serverKinds:Kind[]=['invoices','customers','products','payments','orders','estimates','expenses','racks','employees','works','wages'];
 let server=$derived(serverKinds.includes(kind)&&(listView==='single'||lowTab));
 // The tabs the Works page is on: a template's, an employee's, and its works one by one or grouped (WorksBoard).
 let board=$state<WorksView>(was?.board??{tab:'all',who:'all',view:'records'});
 const answer=new Answer();let srv=$derived(answer.reply);let srvError=$derived(answer.error);
 const who=()=>`${company.id}/${store.user?.id??''}`;
 const srvQuery=(extra:Record<string,string>={})=>{const p=new URLSearchParams({metal,page:String(page),limit:String(size),filter:lowTab?'low':filter});
  if(kind==='invoices')p.set('stage',invoiceStage);if(kind==='orders'){p.set('side',orderSide);p.set('progress',orderProgress)}if(kind==='products')p.set('category',catTab);if(kind==='customers')p.set('sort',custSort);
  if(kind==='racks')p.set('refills','1');if(kind==='works'){p.set('template',board.tab);p.set('employee',board.who);p.set('view',board.view)}
  if(hasRange){if(dateRange.from)p.set('from',dateRange.from);if(dateRange.to)p.set('to',dateRange.to)}
  const q=query.trim();if(q)p.set('q',q);for(const [k,v] of Object.entries(extra))p.set(k,v);return p};
 // Racks ask for a page in every tab, as the counts on their tabs come with it: beside the list for its plain first page, whatever is
 // typed, and in their groups with the name of every rack that can be refilled, as those stand first there too.
 let ask=$derived(server?`${kind}?${srvQuery()}`:kind==='racks'?firstPage(kind,metal,rackWork?{}:{refills:'ids'}):'');
 // Asked again when the request changes or any record changes here or elsewhere (records moves with every save and live update).
 $effect(()=>{if(ask)return answer.ask(who(),ask,records,server&&query.trim()?250:0,came)});
 // What comes with an answer: the ticked rows as they are now, and all the employees' works once the one picked has none here.
 const came=(r:PageReply)=>{const now=r.data.filter(x=>held[x.id]);if(now.length)hold(now);if(r.works?.employee==='all'&&board.who!=='all')board.who='all'};
 // The page after or before this one, asked for as the pointer comes to its button.
 const ahead=(to:number)=>{if(server&&to>=1&&(to-1)*size<(srv?.total??0))pageAhead(who(),`${kind}?${srvQuery({page:String(to)})}`,records)};
 // Every listed row (all its pages), for an export, the printed list, labels or a bulk edit of all listed.
 const srvAll=()=>everyRow(kind,srvQuery());
 // The Works page's list as it is drawn, without its page; and a part of that list the page does not bring by itself (WorksBoard).
 let boardList=$derived.by(()=>{const p=new URLSearchParams(answer.drawn.split('?')[1]);p.delete('page');p.delete('view');return p.toString()});
 const boardMore=(part:Record<string,string>)=>{const p=new URLSearchParams(boardList);for(const [k,v] of Object.entries(part))p.set(k,v);return askPage(`${kind}?${p}`,untrack(()=>records))};
 // Lists that still work in memory load the lists they read the first time they open (v1.69: only those).
 const listKinds:Partial<Record<Kind,Kind[]>>={products:['products','racks']};
 let needs=$derived<Kind[]>(server||rackWork||listView==='settled'?[]:listKinds[kind]??[kind]);
 $effect(()=>{const k=needs;untrack(()=>void store.need(k).catch(e=>toast.error((e as Error).message)))});
 let ready=$derived(server?!!srv:store.has(needs));
 // Invoices by stage: Pending (saved as pending, nothing posted yet), Confirmed (posted), or All, the default; ?stage= opens one.
 let invoiceStage=$state(was?.invoiceStage??(['pending','confirmed'].includes(route.query.get('stage')??'')?route.query.get('stage')!:'all'));
 let pendingCount=$derived(kind!=='invoices'?0:server?(srv?.counts.pending??0):sideAll.filter(x=>x.status==='draft').length);
 let all=$derived(server?(srv?.data??[]):kind==='orders'&&orderProgress!=='all'?sideAll.filter(x=>progressOf(x)===orderProgress):kind==='invoices'&&invoiceStage!=='all'?sideAll.filter(x=>(x.status==='draft')===(invoiceStage==='pending')):sideAll);
 let sideCounts=$derived(kind==='orders'?records.filter(x=>x.kind==='orders').reduce((n,x)=>{n[x.type==='purchase'?1:0]++;return n},[0,0]):[0,0]);
 // Search goes through the API: exact QR or code, then the vector index, so typos and scanned codes still match.
 // Clearing `found` on each keystroke shows local matches immediately while waiting, and `asked` drops stale replies.
 let asked=0;
 $effect(()=>{const q=query.trim();found=null;searchError='';if(!q||server||rackWork)return;const n=++asked;const t=setTimeout(()=>search(q).then(r=>{if(n!==asked)return;const ids=new Set(r.map(x=>x.id));found=all.filter(x=>ids.has(x.id)).sort((a,b)=>r.findIndex(x=>x.id===a.id)-r.findIndex(x=>x.id===b.id));searchError=''}).catch(e=>{if(n!==asked)return;found=null;searchError=(e as Error).message}),250);return()=>{asked++;clearTimeout(t)}});
 const balance=(c:ERPRecord)=>amountOf(c,metal);
 // In gold and silver the main value is fine, not money: customers filter and sort by their fine balance (money in a
 // General metal, which has no fine). Receivable: they owe you; payable: you owe them.
 const mainBal=(c:ERPRecord)=>imit?balance(c):fineOf(c,metal);
 let custSort=$state<'fine'|'name'>(was?.custSort??'fine');
 // A customer's limits at their balance now, the fullest first, and whether one is passed or nearly full.
 const usesOf=(c:ERPRecord)=>limitUses(c,metal,balance(c),imit?0:fineOf(c,metal));
 let settings=$derived(settingsOf(company));
 // An imitation metal (Brass) has no touch or fine: stock and racks show weight and pieces.
 let imit=$derived(isImitation(settings,metal));
 const lowRack=(x:ERPRecord)=>isLowRack(x,settings);
 const statusOf=(x:ERPRecord)=>kind==='products'?(isLow(x)?'low':'ok'):kind==='customers'?limitState(usesOf(x)):kind==='commodities'?x.direction:kind==='invoices'?(x.payState??payState(x,records)):lowRack(x)?'low':x.status;
 const text=(x:ERPRecord)=>`${x.name} ${x.code} ${x.rackItems.map(i=>i.productName).join(' ')} ${x.customerName} ${x.businessName} ${x.phones.join(' ')} ${x.email} ${x.category} ${x.group} ${x.hsn} ${x.qrCode}`.toLowerCase();
 // Trending categories are updated daily in the background onto the company doc and delivered by /api/categories (no extra fetch).
 let trending=$derived.by(()=>{const m=company.trendingCategories?.[metal]??{};return new Map(Object.entries(m).map(([k,v])=>[k.trim().toLowerCase(),v]))});
 const trendOf=(c:string)=>trending.get(c.trim().toLowerCase());
 // Products: category-wise tabs in the product table, in the company's category order + any extra categories present on products.
 let catTab=$state(was?.catTab??'all');
 // Categories are added and edited right here (Add category), and load when the Products page opens, so a new one shows as a tab at once.
 let catOpen=$state(false);
 $effect(()=>{if(kind==='products'&&!store.categories.length)void store.loadCategories().catch(()=>{})});
 // The Pending tags (OnHold): which products pending invoices and works hold, asked again after each reload.
 $effect(()=>{if(kind!=='products')return;void store.refreshed;const m=metal;untrack(()=>store.loadHolds(m).catch(()=>{/* the list shows without its tags */}))});
 let categoryTabs=$derived.by(()=>{
  if(kind!=='products')return [];
  const list:string[]=[];
  const seen=new Set<string>();
  for(const c of [...store.categories,...(server?(srv?.categories??[]).map(x=>x.name):all.map(x=>x.category))]){
   const t=c.trim();
   if(!t)continue;
   const low=t.toLowerCase();
   if(seen.has(low))continue;
   seen.add(low);
   list.push(t);
  }
  return list.map(name=>({name,color:categoryColor(company,name),count:server?(srv?.categories??[]).find(x=>x.name.toLowerCase()===name.toLowerCase())?.count??0:all.filter(x=>x.category.trim().toLowerCase()===name.toLowerCase()).length}));
 });
 let uncatCount=$derived(kind!=='products'?0:server?(srv?.counts.uncategorized??0):all.filter(x=>!x.category.trim()).length);
 // The All tab's count: every product the category tabs split.
 let catAll=$derived(server?(srv?.categories??[]).reduce((n,x)=>n+x.count,0)+uncatCount:all.length);
 // Invoices and payments: date range selection (today, 7 days, this/last month, this year, all, or custom dates; default All).
 type Period='today'|'week'|'month'|'last'|'year'|'all'|'dates';
 const periods:[Period,string][]=[['today','Today'],['week','7 days'],['month','This month'],['last','Last month'],['year','This year'],['all','All'],['dates','Dates']];
 let hasPeriod=$derived(kind==='invoices'||kind==='payments');
 // Expenses & Incomes list the month picked above them (ExpenseMonths), this one at first, or its whole financial year. A
 // search looks through every month.
 let flowMonth=$state(was?.flowMonth??today().slice(0,7));let flowYear=$state(was?.flowYear??yearOf(today().slice(0,7)));
 let hasRange=$derived(hasPeriod||kind==='expenses');
 let period=$state<Period>(was?.period??'all');let from=$state(was?.from??'');let to=$state(was?.to??'');
 const day=(d:Date)=>d.toISOString().slice(0,10);
 const shift=(iso:string,days:number)=>day(new Date(Date.parse(`${iso}T12:00:00Z`)+days*86400000));
 let dateRange=$derived.by(()=>{
  if(kind==='expenses')return query.trim()?{from:'',to:''}:flowRange(flowYear,flowMonth);
  const t=today(),[y,m]=t.split('-').map(Number);
  switch(period){
   case 'today':return {from:t,to:t};
   case 'week':return {from:shift(t,-6),to:t};
   case 'month':return {from:`${t.slice(0,7)}-01`,to:t};
   case 'last':{const first=day(new Date(Date.UTC(y,m-2,1,12)));return {from:first,to:shift(`${t.slice(0,7)}-01`,-1)}}
   case 'year':return {from:`${m>=4?y:y-1}-04-01`,to:t};
   case 'dates':return {from,to};
   default:return {from:'',to:''};
  }
 });
 const inDateRange=(date:string)=>(!dateRange.from||date>=dateRange.from)&&(!dateRange.to||date<=dateRange.to);
 let periodLabel=$derived(period==='all'?'all time':dateRange.from===dateRange.to&&dateRange.from?dateLabel(dateRange.from):`${dateRange.from?dateLabel(dateRange.from):'the start'} – ${dateRange.to?dateLabel(dateRange.to):'today'}`);
 // Until the API answers, the list narrows by plain text so typing feels instant.
 // Racks a temporary rack can refill come first (v1.84), then the low racks, lightest on top; a search keeps its closest
 // match first.
 let refillFrom=$derived(new Set(srv?.refills));
 let rackTabs=$derived<[string,string][]>([['single','Single'],['group','Group wise'],['low',`Low racks (${srv?.statuses.low??0})`],['refill',`Refill (${srv?.counts.refill??0})`],['loose',`Stock on no rack (${srv?.counts.loose??0})`]]);
 const lowFirst=(list:ERPRecord[])=>kind==='racks'&&!query.trim()?[...list].sort((a,b)=>Number(refillFrom.has(b.id))-Number(refillFrom.has(a.id))||Number(lowRack(b))-Number(lowRack(a))||(lowRack(a)?a.weightMg-b.weightMg:0))
  // Customers, top to bottom by fine: the biggest balance first (receivable before payable at the same size), or by name.
  :kind==='customers'&&!query.trim()?[...list].sort((a,b)=>custSort==='name'?a.name.localeCompare(b.name):filter==='payable'?mainBal(a)-mainBal(b):filter==='receivable'?mainBal(b)-mainBal(a):Math.abs(mainBal(b))-Math.abs(mainBal(a))||mainBal(b)-mainBal(a)):list;
 let filtered=$derived(server?all:lowFirst((found??all.filter(x=>text(x).includes(query.trim().toLowerCase()))).filter(x=>(!lowTab||lowRack(x))&&(filter==='all'||statusOf(x)===filter||(kind==='invoices'&&(filter==='tax'?!x.noTax:filter==='notax'&&x.noTax))||(kind==='expenses'&&(filter==='income'?x.direction==='income':filter==='expense'&&x.direction!=='income'))||(kind==='customers'&&(filter==='receivable'?mainBal(x)>0:filter==='payable'&&mainBal(x)<0)))&&(kind!=='products'||listView!=='single'||catTab==='all'||(catTab==='__none__'? !x.category.trim():x.category.trim().toLowerCase()===catTab.toLowerCase()))&&(!hasRange||inDateRange(x.date)))));
 // Expenses & Incomes: money in and out of what is listed, and what is left.
 // Orders' tab counts and expenses' totals come from the server in its lists.
 let progressShown=$derived(server&&kind==='orders'?(srv?.counts??{}):progressCounts);
 let sideShown=$derived(server&&kind==='orders'?[srv?.counts.received??0,srv?.counts.sent??0]:sideCounts);
 let flowTotals=$derived(kind==='expenses'&&server?{in:srv?.counts.inPaise??0,out:srv?.counts.outPaise??0}:kind==='expenses'?filtered.reduce((t,x)=>{if(x.direction==='income')t.in+=x.amountPaise;else t.out+=x.amountPaise;return t},{in:0,out:0}):{in:0,out:0});
 const flowSign=(r:ERPRecord)=>r.direction==='income'?'+':'−';
 let filters=$derived([...(kind==='customers'?['receivable','payable']:[]),...new Set(server?Object.keys(srv?.statuses??{}):all.map(statusOf)),...(kind==='invoices'?['tax','notax']:[]),...(kind==='expenses'?['expense','income']:[])].filter(Boolean));
 let custCounts=$derived(kind==='customers'&&server?{receivable:srv?.counts.receivable??0,payable:srv?.counts.payable??0}:kind==='customers'?all.reduce((n,x)=>{const v=mainBal(x);if(v>0)n.receivable++;else if(v<0)n.payable++;return n},{receivable:0,payable:0}):{receivable:0,payable:0});
 // What a filter's option says: customers' receivable and payable carry their counts.
 const filterLabel=(f:string)=>f==='receivable'||f==='payable'?`${f==='receivable'?'Receivable':'Payable'}${imit?'':' fine'} (${custCounts[f]})`:statusLabels[f]||({tax:'With tax',notax:'Without tax',expense:'Expenses',income:'Incomes'} as Record<string,string>)[f]||f;
 // A delete or a narrower search can leave the page past the end; show the last page there is.
 let count=$derived(server?(srv?.total??0):filtered.length);
 let shown=$derived(server?(srv?.page??1):Math.min(page,Math.max(1,Math.ceil(filtered.length/size))));
 let rows=$derived(server?all:filtered.slice((shown-1)*size,shown*size));
 // A search shows its nearest matches on the page in full and the rest dimmed (v1.72).
 // Results 60% near the search or nearer show in full, the rest dimmed (types.ts, faintScores).
 let faint=$derived(query.trim()?faintScores(rows.map(r=>searchScore(r,query))):[] as boolean[]);
 const weightOf=(x:ERPRecord)=>kind==='products'?stockTotal(x):x.weightMg;
 // The racks holding a product, with its weight on each.
 const racksOf=(p:ERPRecord)=>(p.racksHeld as unknown as {rack:ERPRecord;weightMg:number;pieces:number}[]|undefined)??records.filter(x=>x.kind==='racks').map(rack=>{const own=rack.rackItems.filter(i=>i.productId===p.id);return {rack,weightMg:own.reduce((s,i)=>s+i.weightMg,0),pieces:piecesOf(own)}}).filter(x=>x.weightMg>0||x.pieces>0);
 const view=(r:ERPRecord)=>`/${kindPath(kind)}/${r.id}`;
 // A row's name and the line under it, in the table and on a phone's card alike.
 const titleOf=(r:ERPRecord)=>['customers','products','racks','commodities','employees'].includes(kind)?r.name:r.code;
 const sub=(r:ERPRecord)=>kind==='customers'?r.businessName||r.code:['products','racks','commodities','employees'].includes(kind)?r.code:kind==='works'?`${r.name} · ${workLabel(r,company)}`:kind==='wages'?`${r.method}${r.fineMg&&!imit?` · ${grams(r.fineMg)}`:''}`:kind==='orders'?`${r.type==='purchase'?'Purchase order · ':''}${r.name||`${r.lines.length} line${r.lines.length===1?'':'s'}`}${r.aesTo?' · sent on AES':''}`:kind==='payments'?`${r.direction==='paid'?'Paid':'Received'} · ${paymentParts(r).map(p=>p.label).join(' + ')}`:kind==='invoices'?`${invoiceTypes[r.type]||'Sales'} · ${taxLabel(r)}${r.dueDate?` · due ${dateLabel(r.dueDate)}`:''}`:kind==='expenses'?`${r.direction==='income'?'Income':'Expense'} · ${r.category}`:r.dueDate?`Valid until ${dateLabel(r.dueDate)}`:'';
 // A phone's card: who or what, and when (the table's middle columns, in one line).
 const cardLine=(r:ERPRecord)=>kind==='customers'||kind==='employees'?[r.phones[0]||(kind==='customers'?'No phone':''),r.city||r.address].filter(Boolean).join(' · '):kind==='products'?r.category:kind==='racks'?[r.group,`${r.rackItems.length} product${r.rackItems.length===1?'':'s'}`].filter(Boolean).join(' · '):kind==='commodities'?`${r.metal} ${r.purity} · ${dateLabel(r.date)}`:`${kind==='expenses'?r.name:r.customerName||'—'} · ${kind==='orders'?(r.dueDate?`due ${dateLabel(r.dueDate)}`:'no due date'):dateLabel(r.date)}${kind==='works'?` · ${workDetail(r,workShown)}`:''}`;
 // The card's figure on the right, and the small line under it.
 const figure=(r:ERPRecord)=>kind==='customers'||kind==='employees'?owed(balance(r),money):kind==='products'?qtyLabel(stockTotal(r),piecesOf(r.stocks)):kind==='racks'?qtyLabel(r.weightMg,piecesOf(r.rackItems)):kind==='commodities'?(r.direction==='check'?grams(r.weightMg):`${r.direction==='out'?'−':'+'}${grams(r.weightMg)}`):kind==='payments'?paymentParts(r).map(p=>p.short).join(' + '):kind==='expenses'?`${flowSign(r)}${money(r.amountPaise)}`:money(r.amountPaise);
 const figureNote=(r:ERPRecord)=>kind==='customers'&&!imit?`${owed(fineOf(r,metal),grams)} fine`:kind==='products'?`${money(gramRatePaise(rateUnits.g,r.saleRatePaise))} / ${rateUnits.g}`:kind==='racks'&&lowRack(r)?`Low at ${grams(rackLimit(r,settings))}`:lined&&!imit?`${grams(docFine(r))} fine`:kind==='wages'&&r.fineMg&&!imit?grams(r.fineMg):kind==='invoices'&&r.paidPaise>0&&r.status!=='paid'?`${money(r.paidPaise)} paid`:'';
 let lined=$derived(['invoices','estimates','orders'].includes(kind));
 // Issued invoices and payments keep the party's balance and fine from just before and after they posted.
 let posted=$derived(kind==='invoices'||kind==='payments');
 // The racks whose labels are wanted: the ticked ones as they are now, or all listed.
 const labelRacks=async()=>{await latest();return chosenRows.length?chosenRows:server?srvAll():filtered};
 async function rackPDF(){try{await withPDF('racks',async pdf=>pdf.exportRackSheetsPDF(await labelRacks(),records,getLabelSize('rack')))}catch(e){toast.error((e as Error).message)}}
 async function rackPrint(){try{await printRackSheets(await labelRacks(),records)}catch(e){toast.error((e as Error).message)}}
 const exportCSV=()=>downloading(`csv:${kind}`,async()=>{const list=server?await srvAll().catch(e=>{toast.error((e as Error).message);return null}):filtered;if(!list)return;const csv=[['Reference','Name','Status','Metal','Weight (g)','Amount (INR)','Date'],...list.map(x=>[x.code,x.name||x.customerName,statusOf(x),x.metal||metal,String((kind==='customers'||kind==='employees'?fineOf(x,metal):kind==='wages'?x.fineMg:weightOf(x))/1000),String((kind==='customers'||kind==='employees'?balance(x):kind==='products'?x.saleRatePaise:x.amountPaise)/100),x.date])];const cell=(v:string)=>'"'+(/^[=+@\-\t\r]/.test(v)?"'":'')+v.replaceAll('"','""')+'"';saveFile(new Blob([String.fromCharCode(0xfeff)+csv.map(r=>r.map(cell).join(',')).join('\r\n')],{type:'text/csv;charset=utf-8'}),`AnnexOne-${kindPath(kind)}.csv`)});
 async function confirmDelete(){if(!deleting)return;deleteBusy=true;try{const {id}=deleting;await remove(deleting);tick([id],false);deleting=null}catch{/* the toast shows why */}finally{deleteBusy=false}}
 // Ticked racks that are still listed; deleted ones drop out of the ticks.
 // A server list keeps the ticked rows, so a tick on another page still counts, also after coming back to the list.
 let held=$state.raw<Record<string,ERPRecord>>(was?.held??{});
 const hold=(rows:ERPRecord[])=>{held={...held,...Object.fromEntries(rows.map(r=>[r.id,{...held[r.id],...r}]))}};
 // Racks and works go in the list's order, the newest first, in whatever order they were ticked: labels print so, and of works of one day
 // that are merged the first made stays (mergeworks.ts). A list that is in memory as a whole says how each of them is now.
 let chosenRows=$derived.by(()=>{
  const rows=chosen.map(id=>held[id]).filter(r=>r&&inMetal(r,metal));
  if(server&&kind==='products')return rows;
  if(!server||store.has([kind]))return sideAll.filter(x=>chosen.includes(x.id)).map(x=>held[x.id]?{...held[x.id],...x}:x);
  return rows.sort((a,b)=>(b.madeAt??0)-(a.madeAt??0)||a.id.localeCompare(b.id));
 });
 // Reads the ticked rows again before something is done with them: one ticked on another page may have changed since, or be gone.
 async function latest(){
  if(!server||!chosen.length||store.has([kind]))return;
  const ids=[...chosen],now:ERPRecord[]=[];for(let i=0;i<ids.length;i+=200)now.push(...(await askPage(`${kind}?${new URLSearchParams({metal,ids:ids.slice(i,i+200).join(',')})}`,records)).data);
  hold(now);tick(ids.filter(id=>!now.some(r=>r.id===id)),false);
 }
 // What the labels and bulk edit act on: every ticked row, also one a search now hides, or all listed.
 let listed=$state<ERPRecord[]|null>(null);
 let picked=$derived(chosenRows.length?chosenRows:server?(listed??all):filtered);
 // A server list holds one page: acting on all listed loads every listed row first.
 async function withAll(go:()=>void){if(server&&!chosenRows.length){const list=await srvAll().catch(e=>{toast.error((e as Error).message);return null});if(!list)return;listed=list}else listed=null;go()}
 let bulkOpen=$state(false);let statementOpen=$state(false);
 async function askBulk(){try{await latest();bulkOpen=chosenRows.length>0}catch(e){toast.error((e as Error).message)}}
 async function confirmBulk(){deleteBusy=true;const n=chosenRows.length;try{await removeMany(chosenRows,r=>tick([r.id],false));toast.success(`Deleted ${n} ${n===1?kindLabels[kind].one.toLowerCase():label}`);chosen=[];bulkOpen=false}catch(e){toast.error((e as Error).message)}finally{deleteBusy=false}}
 // Racks tick for labels and deleting, products for bulk edit (the ticked ones, or all listed).
 let ticks=$derived(kind==='racks'||(kind==='products'&&writable));
 // By id, not bind:group, which keeps only the boxes on screen: rows on another page or in a collapsed group stay ticked.
 // rows: the rows of those ids, when they are not among the page's own (a group's works).
 const tick=(ids:string[],on:boolean,rows=all)=>{if(on&&ids.length)hold(rows.filter(r=>ids.includes(r.id)));chosen=on?[...new Set([...chosen,...ids])]:chosen.filter(id=>!ids.includes(id))};
 let editOpen=$state(false);
 // Change catalog: the ticked products (or all listed, or the one a row's menu names) public or not.
 let catalogRows=$state<ERPRecord[]|null>(null);
 async function saveBulk(edit:BulkEdit){const reply=await bulkEdit(edit,kind);chosen=[];return reply}
 let ranged=$derived(kind==='products');
 // Customers and employees have a tab of what Settlement closed.
 let settles=$derived(kind==='customers'||kind==='employees');
 // Weight columns: an employee's, where one of them has fine or a template pays by difference; a work payment's, where one has a weight.
 let empWeight=$derived(kind==='employees'&&!imit&&(!!srv?.counts.weighed||(company.workTemplates??[]).some(t=>t.type==='diff')));
 let hasWageWeight=$derived(kind==='wages'&&!!srv?.counts.weighed);
 // Work templates: the company's names for types of work (Works and Employees lists).
 let templatesOpen=$state(false);
 // Pay slips: many employees' works and what is to pay, printed together (Works, Work payments and Employees lists).
 let slipsOpen=$state(false);
 let groupOpen=$state(false);let groupStart=$state({group:'',parent:'',ids:[] as string[]});
 // A rack group is picked from all the racks, which load the first time.
 async function openGroup(group:string,ids:string[],parent=''){try{await store.need(['racks'])}catch(e){toast.error((e as Error).message);return}groupStart={group,parent,ids};groupOpen=true}
 const editGroup=(group:string)=>openGroup(group,sideAll.filter(x=>x.group===group).map(x=>x.id));
 // Right-click a row (long-press on a phone) for all it can do: View, Edit, Print, Instant Print, its PDF, Delete (rowmenu.ts).
 // An order still open converts to its invoice from its row too, step by step (OrderConvert: party and bill type, products, then
 // the rest and save), and the invoice opens.
 let converting=$state<ERPRecord|null>(null);let convertOpen=$state(false);
 // Converting needs the order whole, as its row holds only what the list shows; the dialog brings the rest itself.
 const convertOrder=(r:ERPRecord)=>{void store.papers(r,metal).then(p=>{converting=p.record;convertOpen=true}).catch(e=>toast.error((e as Error).message))};
 // A completed order not yet invoiced converts too.
 const convertible=(r:ERPRecord)=>r.kind==='orders'&&['open','in_progress','ready','completed'].includes(r.status)&&!r.convertedId;
 // A row holds only what the list shows: printing one asks for the record and what its papers read (store.papers).
 const rowMenu=(r:ERPRecord)=>recordMenu(r,{company,papers:x=>store.papers(x,metal),metal,writable,remove:x=>deleting=x},convertible(r)?[{label:'Convert to invoice',icon:ArrowRight,run:()=>convertOrder(r),disabled:!canWrite(store.user?.role??'','invoices')?'Your role cannot make invoices':r.lines.length?false:'Add product lines first'}]:r.kind==='products'&&writable?[{label:'Change catalog',icon:Globe,run:()=>catalogRows=[r]}]:[]);
 $effect(()=>memory.keep({query,filter,page,chosen:[...chosen],held:Object.fromEntries(chosen.filter(id=>held[id]).map(id=>[id,held[id]])),board:{...board},orderSide,orderProgress,listView,custSort,invoiceStage,catTab,flowMonth,flowYear,period,from,to}));
 // The page last read of this very list is drawn with the first paint; the effect above asks whether anything on it changed.
 untrack(()=>{if(ask)answer.held(who(),ask)});
</script>
{#snippet card(r:ERPRecord,i:number)}
 <article class={['record-card transition-opacity',faint[i]&&'opacity-50']} data-menu={i}>
  <div class="flex items-start gap-3">
   {#if ticks}<Checkbox class="relative z-10 mt-0.5 shrink-0" aria-label={`Select ${r.name||r.code}`} checked={chosen.includes(r.id)} onCheckedChange={v=>tick([r.id],v)}/>{/if}
   {#if kind==='products'&&r.images[0]}<button type="button" class="relative z-10 shrink-0 cursor-zoom-in rounded-md" aria-label={`See the photos of ${r.name}`} onclick={()=>viewImages(r.images,0,r.name)}><img src={imageSrc(r.images[0],true)} loading="lazy" alt="" class="size-12 rounded-md border object-cover"/></button>{/if}
   <div class="min-w-0 flex-1">
    <a class="block truncate font-semibold after:absolute after:inset-0 after:rounded-lg" href={view(r)}>{titleOf(r)}{#if kind==='racks'&&r.box}<span class="ml-1.5 rounded border px-1.5 py-0.5 text-xs font-medium">Box</span>{/if}{#if kind==='racks'&&r.temp}<span class="ml-1.5 rounded border border-amber-500/50 bg-amber-500/10 px-1.5 py-0.5 text-xs font-medium text-amber-800">Temporary</span>{/if}{#if r.refill}<span class="ml-1.5 inline-flex items-center gap-1 rounded border border-amber-500/50 bg-amber-500/10 px-1.5 py-0.5 text-xs font-medium text-amber-800"><ArrowRightLeft class="size-3"/>Refill ready</span>{/if}{#if kind==='orders'&&r.invoiceIds?.length&&!r.convertedId}<span class="ml-1.5 rounded border px-1.5 py-0.5 text-xs font-medium">Part invoiced</span>{/if}{#if isAffiliate(r)}<span class="ml-1.5 rounded border px-1.5 py-0.5 text-xs font-medium">Affiliate</span>{/if}</a>
    {#if sub(r)}<div class="label truncate">{sub(r)}</div>{/if}
   </div>
   {#if kind==='customers'}<div class="flex shrink-0 gap-3 text-right">{#if !imit}<Owed value={fineOf(r,metal)} format={grams} suffix=" fine" amount="text-base"/>{/if}<Owed value={balance(r)} format={money}/></div>
   {:else if kind==='employees'}<div class="flex shrink-0 gap-3 text-right"><Owed value={balance(r)} format={money}/>{#if !imit&&empWeight}<Owed value={fineOf(r,metal)} format={grams}/>{/if}</div>
   {:else}<div class="shrink-0 text-right"><div class="font-semibold tabular-nums">{figure(r)}</div>{#if figureNote(r)}<div class="label tabular-nums">{figureNote(r)}</div>{/if}</div>{/if}
  </div>
  <div class="flex items-center justify-between gap-2">
   <div class="flex min-w-0 flex-wrap items-center gap-2">
    {#if !['customers','products','racks'].includes(kind)||['low','over','near'].includes(statusOf(r))}<Status value={statusOf(r)}/>{/if}{@render touchMark(r)}{#if kind==='products'}<OnHold hold={store.holdOf(r)} stock={{mg:stockTotal(r),pcs:piecesOf(r.stocks)}}/>{/if}
    {#if kind==='customers'}<CreditScore score={r.credit??creditScore(r.id,store.records,undefined,metal)} compact/>{/if}
    {#if cardLine(r)}<span class="label inline-flex min-w-0 items-center gap-1.5 truncate">{#if kind==='products'&&r.category&&categoryColor(company,r.category)}<span class="size-2 shrink-0 rounded-full" style:background={categoryColor(company,r.category)}></span>{/if}{cardLine(r)}{#if kind==='products'&&r.category&&trendOf(r.category)}<TrendingUp class="size-3.5 shrink-0 text-emerald-600" aria-label="Trending"/>{/if}</span>{/if}
   </div>
   <div class="relative z-10 flex shrink-0 gap-0.5">
    {#if lowTab&&writable}<Button size="sm" href={`${view(r)}?fill=1`}><PackagePlus data-icon="inline-start"/>Fill</Button>{/if}
    {#if writable&&canEdit(r)}<a data-slot="button" class={rowButton} href={`${view(r)}/edit`} aria-label={`Edit ${r.code}`}>{@render editIcon()}</a>{/if}
    {#if writable&&canDelete(r)}<button type="button" data-slot="button" class={rowButton} aria-label={`Delete ${r.code}`} onclick={()=>deleting=r}>{@render deleteIcon()}</button>{/if}
    {#if kind==='racks'}<button type="button" data-slot="button" class={rowButton} aria-label={`Print the label of ${r.name}`} onclick={()=>printRackSheets([r],records).catch(e=>toast.error((e as Error).message))}>{@render printIcon()}</button>
    {:else}<a data-slot="button" class={rowButton} href={`${view(r)}?print=1`} aria-label={`Print ${r.code}`}>{@render printIcon()}</a>{/if}
   </div>
  </div>
 </article>
{/snippet}
{#if grouped||settles}<Tabs.Root bind:value={listView} onValueChange={()=>{if(kind==='racks'){filter='all';page=1}}}><Tabs.List variant="line" class="no-print no-scrollbar mb-3 h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label={`List ${label}`}>
 {#each ranged?[['single','Single'],['range','Range groups'],['low','Low stock']]:grouped?rackTabs:[['single',kindLabels[kind].many],['settled','Settled data']] as [value,tab] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{tab}</Tabs.Trigger>{/each}
</Tabs.List></Tabs.Root>{/if}
{#if kind==='orders'}<Tabs.Root value={orderSide} onValueChange={v=>{orderSide=v;page=1;filter='all'}}><Tabs.List variant="line" class="no-print no-scrollbar mb-3 h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Orders">
 {#each [['received',`Received orders (${sideShown[0]})`],['sent',`Sent orders (${sideShown[1]})`]] as [value,tab] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{tab}</Tabs.Trigger>{/each}
</Tabs.List></Tabs.Root>
<p class="label no-print mb-3">{orderSide==='sent'?'Purchase orders you sent to suppliers, and orders you placed on other businesses’ shops.':'Orders your customers placed with you. Those from your shopping links carry the Link order tag, with the buyer’s address and payment.'}</p>
<ToggleGroup.Root type="single" variant="outline" size="sm" class="no-print mb-3" value={orderProgress} onValueChange={v=>{if(v){orderProgress=v;page=1;filter='all'}}} aria-label="Order progress">
 {#each [['unfinished','Unfinished'],['completed','Completed'],['all','All']] as [value,text] (value)}<ToggleGroup.Item {value} class="px-3">{text}{value!=='all'?` (${progressShown[value]??0})`:''}</ToggleGroup.Item>{/each}
</ToggleGroup.Root>{/if}
{#if kind==='invoices'}<ToggleGroup.Root type="single" variant="outline" size="sm" class="no-print mb-3" value={invoiceStage} onValueChange={v=>{if(v){invoiceStage=v;page=1;filter='all'}}} aria-label="Invoice stage">
 {#each [['pending','Pending'],['confirmed','Confirmed'],['all','All']] as [value,text] (value)}<ToggleGroup.Item {value} class="gap-1.5 px-3">{text}{#if value==='pending'}<span class={['rounded-full px-1.5 text-[11px] font-semibold tabular-nums',pendingCount?'bg-amber-500 text-white':'bg-muted text-muted-foreground']}>{pendingCount}</span>{/if}</ToggleGroup.Item>{/each}
</ToggleGroup.Root>{/if}
{#if listView==='settled'}<Settlements {store} type={kind==='employees'?'employees':'customers'} writable={settleable}/>
{:else}
<div class="no-print flex flex-wrap items-center gap-2">
 <div class="relative min-w-56 flex-1 max-sm:basis-full"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" enterkeyhint="search" aria-label={`Search ${label}`} placeholder={kind==='products'||kind==='racks'?'Search name, code or scan a QR code…':`Search ${label}…`} bind:value={query} oninput={()=>page=1}/></div>
 <!-- Phones: the filter and the buttons make one row that scrolls sideways; wider screens wrap them beside the search. -->
 {#if !rackWork}<div class="no-scrollbar -mx-3 flex w-[calc(100%+1.5rem)] items-center gap-2 overflow-x-auto px-3 sm:contents">
 {#if kind!=='commodities'&&!lowTab}<NativeSelect class="w-auto shrink-0" aria-label="Filter" bind:value={filter} onchange={()=>page=1}><option value="all">All {label}</option>{#each filters as f}<option value={f}>{filterLabel(f)}</option>{/each}</NativeSelect>{/if}
  {#if kind==='customers'}<NativeSelect class="w-auto shrink-0" aria-label="Order customers" bind:value={custSort} onchange={()=>page=1}><option value="fine">{imit?'Balance':'Fine'}: biggest first</option><option value="name">Name A–Z</option></NativeSelect>{/if}
 {#if kind==='racks'&&writable}<Button variant="outline" onclick={()=>openGroup('',chosenRows.map(x=>x.id))}><Layers data-icon="inline-start"/>Rack group{chosenRows.length?` (${chosenRows.length})`:''}</Button>{/if}
 {#if kind==='invoices'&&!imit}<Button variant="outline" href="/purity"><FlaskConical data-icon="inline-start"/>Purity Counter</Button><Button variant="outline" href="/retail"><Store data-icon="inline-start"/>Retail invoices</Button>{/if}
 {#if kind==='works'||kind==='employees'}<Button variant="outline" onclick={()=>templatesOpen=true}><Hammer data-icon="inline-start"/>Work templates</Button>{/if}
 {#if kind==='works'||kind==='wages'||kind==='employees'}<Button variant="outline" onclick={()=>slipsOpen=true}><ReceiptText data-icon="inline-start"/>Pay slips</Button>{/if}
 {#if kind==='racks'}
  <!-- Racks print and export only as labels, at the size in Settings: the ticked racks, or all listed. -->
  <Button variant="outline" disabled={!count} onclick={rackPrint}><Printer data-icon="inline-start"/>Print label{(chosenRows.length||count)===1?'':'s'} ({chosenRows.length||count})</Button>
  <Button variant="outline" disabled={!count} onclick={rackPDF}><FileStack data-icon="inline-start"/>Label PDF ({chosenRows.length||count})</Button>
  {#if writable&&chosenRows.length}<Button variant="outline" onclick={askBulk}><Trash2 data-icon="inline-start"/>Delete ({chosenRows.length})</Button>{/if}
 {:else}
  {#if kind==='commodities'}{#if writable}<Button variant="outline" href="/metal-stock/new?check"><ClipboardCheck data-icon="inline-start"/>Stock check</Button>{/if}<Button variant="outline" onclick={()=>statementOpen=true}><BookOpen data-icon="inline-start"/>Statement</Button>{/if}
  {#if kind==='products'&&writable}<Button variant="outline" disabled={!picked.length} onclick={()=>withAll(()=>editOpen=true)}><Pencil data-icon="inline-start"/>Bulk edit ({chosenRows.length||count})</Button><Button variant="outline" disabled={!picked.length} onclick={()=>withAll(()=>catalogRows=picked)}><Globe data-icon="inline-start"/>Change catalog ({picked.length})</Button>{/if}
  {#if kind==='products'}<Button variant="outline" href="/pdf-maker" title={chosenRows.length?'A brochure of the ticked products':'A brochure of your products: tick some here, or choose them there by category or range'} onclick={()=>{brochurePicks.ids=chosenRows.map(x=>x.id)}}><BookImage data-icon="inline-start"/>PDF brochure{chosenRows.length?` (${chosenRows.length})`:''}</Button>{/if}
  <Button variant="outline" onclick={exportCSV}><Download data-icon="inline-start"/>Export</Button>
  <Button variant="outline" onclick={()=>print()}><Printer data-icon="inline-start"/>Print list</Button>
 {/if}
 </div>{/if}
</div>
{#if searchError}<p class="mt-2 text-destructive">{searchError}</p>{/if}
{#if hasPeriod}<div class="no-print mt-3 flex flex-wrap items-center gap-2">
 <ToggleGroup.Root type="single" variant="outline" size="sm" class="no-scrollbar max-w-full flex-nowrap justify-start overflow-x-auto" value={period} onValueChange={v=>{if(!v)return;period=v as typeof period;page=1;if(v==='dates'&&!from){from=`${today().slice(0,7)}-01`;to=today()}}} aria-label="Date range">{#each periods as [value,label] (value)}<ToggleGroup.Item {value} class="shrink-0">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
 {#if period==='dates'}<label class="flex items-center gap-1.5 text-sm"><span class="label">From</span><Input type="date" class="w-40" bind:value={from} max={to||undefined} oninput={()=>page=1}/></label><label class="flex items-center gap-1.5 text-sm"><span class="label">to</span><Input type="date" class="w-40" bind:value={to} min={from||undefined} oninput={()=>page=1}/></label>{/if}
 <span class="label">{periodLabel}</span>
</div>{/if}
{#if kind==='products'&&listView==='single'}<Tabs.Root value={catTab} onValueChange={v=>{catTab=v;page=1}} class="mt-3"><Tabs.List variant="line" class="no-print no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Product categories">
 <Tabs.Trigger value="all" class="flex-none shrink-0 px-3 py-2 text-sm font-medium">All ({catAll})</Tabs.Trigger>
 {#each categoryTabs as cat (cat.name)}<Tabs.Trigger value={cat.name} class="flex-none shrink-0 gap-1.5 px-3 py-2 text-sm font-medium">{#if cat.color}<span class="size-2.5 shrink-0 rounded-full" style:background={cat.color}></span>{/if}{cat.name} ({cat.count}){#if trendOf(cat.name)}<TrendingUp class="size-3.5 text-emerald-600" aria-label={`Trending: selling ${trendOf(cat.name)?.toFixed(1)}× its usual`}/>{/if}</Tabs.Trigger>{/each}
 {#if uncatCount>0}<Tabs.Trigger value="__none__" class="flex-none shrink-0 px-3 py-2 text-sm font-medium">Uncategorized ({uncatCount})</Tabs.Trigger>{/if}
 {#if writable}<Button variant="ghost" size="sm" class="ml-auto shrink-0" onclick={()=>catOpen=true}><Plus data-icon="inline-start"/>Add category</Button>{/if}
</Tabs.List></Tabs.Root>{/if}
{#if catOpen}<Dialog.Root bind:open={catOpen}><Dialog.Content class="max-h-[85vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>Product categories</Dialog.Title><Dialog.Description>Add, rename, color and order them; each shows as a tab on this page. Pick one on a product’s form.</Dialog.Description></Dialog.Header><Categories {store} canEdit={writable}/></Dialog.Content></Dialog.Root>{/if}
{#if kind==='expenses'&&srv}{const only=$derived(filter==='income'?'Incomes':filter==='expense'?'Expenses':filter==='all'?'':filter)}
 <ExpenseMonths months={srv.months??[]} bind:year={flowYear} bind:month={flowMonth} picked={()=>page=1} listed={flowTotals} narrowed={query.trim()?`Found in every month${only?` · ${only}`:''}`:only?`${only} · ${flowMonth?monthName(flowMonth):yearName(flowYear)}`:''}/>
{/if}
<!-- What the products listed cost: at each one's purchase rate, or its category's default price. -->
{#if kind==='products'&&server&&srv?.counts.costPaise}<p class="mt-3 text-sm"><span class="label">Total cost of the stock listed</span> <strong class="font-semibold tabular-nums">{money(srv.counts.costPaise)}</strong>{#if srv.counts.unpriced}<span class="label"> · {srv.counts.unpriced} in stock {srv.counts.unpriced===1?'has':'have'} no purchase rate or category price</span>{/if}</p>{/if}
{#if kind==='racks'&&(listView==='refill'||listView==='loose')}<RackRefills {store} {metal} {writable} {query} show={listView}/>{/if}
{#if lowTab}<p class="label mt-3">{settings.rackLowMg?`Racks at ${grams(settings.rackLowMg)} or less, or at their own low weight, the lightest first.`:'Racks at their own low weight or less, the lightest first.'} <a class="underline" href="/settings?tab=racks">Set the low weight</a></p>{/if}
{#if rackWork}<!-- drawn above -->
{:else if !ready}{#if server&&srvError}<p class="label mt-6 py-12 text-center">{srvError}</p>{:else}<div class="mt-4"><PageSkeleton/></div>{/if}
{:else if kind==='commodities'}<MetalStockBook {company} {records} rows={filtered} {metal} {writable} remove={r=>deleting=r} menu={rowMenu}/>
<!-- Works: a tab for each work template and a grouped view by job and employee, as in Annex Enterprise. -->
{:else if kind==='works'}{#if srv?.works}<WorksBoard works={srv.works} {rows} total={count} {shown} {size} list={boardList} bind:board go={to=>page=to} {ahead} more={boardMore} {company} {writable} remove={r=>deleting=r} {chosen} chosenWorks={chosenRows} {tick} removeChosen={askBulk} {latest} merge={(ids,date)=>store.mergeWorks(ids,date)} menu={rowMenu}/>{/if}
{:else if listView==='range'&&ranged}<div class="mt-4"><RangeGroups {store} {company} {records} {metal} {writable} query={query.trim()} menu={rowMenu}/></div>
{:else if listView==='low'&&ranged}<div class="mt-4"><LowStock {store} {company} {records} {metal} writable={writable&&canWrite(store.user?.role??'','orders')} query={query.trim()} menu={rowMenu}/></div>
{:else if listView==='group'&&kind==='racks'}<div class="mt-4"><GroupList {kind} rows={filtered} {writable} {ticks} {chosen} {tick} searching={!!query.trim()} {racksOf} {lowRack} edit={editGroup} menu={rowMenu} hold={p=>store.holdOf(p)} addInside={parent=>openGroup('',chosenRows.filter(x=>inGroup(x.group,parent)).map(x=>x.id),parent)}/></div>
{:else}
<!-- Phones: a card per record; tablets and wider screens: the table. Printing always prints the table. Only the one that shows is made (shown.svelte.ts). -->
{#if rows.length&&look.cards}<TableMenu {rows} menu={rowMenu} class="mt-3 grid gap-2 md:hidden print:hidden">{#each rows as r,i (r.id)}{@render card(r,i)}{/each}</TableMenu>{/if}
{#if look.table||!rows.length}<div class={['mt-4 overflow-x-auto rounded-lg border px-2',rows.length&&'hidden md:block print:block']}>
 {#if rows.length}
 <TableMenu {rows} menu={rowMenu}><Table.Root class="data-table w-full"><thead><tr>
  {#if ticks}<th class="no-print"><Checkbox aria-label={`Select all ${label} on this page`} checked={rows.length>0&&rows.every(x=>chosen.includes(x.id))} onCheckedChange={v=>tick(rows.map(x=>x.id),!!v)}/></th>{/if}
  {#if kind==='customers'}<th>Customer</th><th>Phone</th><th>Address</th>{#if !imit}<th class="num">Fine {metal.toLowerCase()}</th>{/if}<th class="num">Balance</th><th title="Average days to pay a bill: green 30 or less, black up to 60, red more">Pays in</th>
  {:else if kind==='employees'}<th>Employee</th><th>Phone</th><th>Address</th><th class="num">Balance</th>{#if empWeight}<th class="num">Weight ({metal.toLowerCase()})</th>{/if}
  {:else if kind==='products'}<th>Product</th><th>Category · HSN</th><th>{imit?'Stock':'Stock by purity'}</th><th>Racks</th><th class="num">Total</th><th class="num">{rateUnits.g==='kg'?'Sale rate / kg':'Sale rate / g'}</th>
  {:else if kind==='racks'}<th>Rack</th><th>Group</th><th>QR code</th><th>Products</th><th class="num">Weight</th>
  {:else}<th>Reference</th><th>{kind==='expenses'?'Description':kind==='wages'?'Employee':'Customer'}</th><th>{kind==='orders'?'Due':'Date'}</th>{#if lined&&!imit}<th class="num">Fine {metal.toLowerCase()}</th>{:else if hasWageWeight}<th class="num">Weight</th>{/if}<th class="num">Amount</th>{#if posted}<th class="num">Balance before</th><th class="num">Balance after</th>{/if}{/if}
  <th>Status</th><th class="no-print text-right">Actions</th>
 </tr></thead><tbody>
 {#each rows as r,i (r.id)}<tr data-menu={i} class={faint[i]?'opacity-50 transition-opacity hover:opacity-100':''}>
  {#if ticks}<td class="no-print"><Checkbox aria-label={`Select ${r.name}`} checked={chosen.includes(r.id)} onCheckedChange={v=>tick([r.id],!!v)}/></td>{/if}
  <td><div class="flex items-center gap-2.5">{#if kind==='products'&&r.images[0]}<button type="button" class="shrink-0 cursor-zoom-in rounded" aria-label={`See the photos of ${r.name}`} title="See the photos" onclick={()=>viewImages(r.images,0,r.name)}><img src={imageSrc(r.images[0],true)} loading="lazy" alt="" class="size-9 rounded border object-cover"/></button>{/if}<div class="min-w-0"><a class="text-left font-medium hover:underline" href={view(r)}>{titleOf(r)}</a>{#if kind==='racks'&&r.box}<span class='ml-1.5 rounded border px-1.5 py-0.5 text-xs font-medium'>Box</span>{/if}{#if kind==='racks'&&r.temp}<span class="ml-1.5 rounded border border-amber-500/50 bg-amber-500/10 px-1.5 py-0.5 text-xs font-medium text-amber-800">Temporary</span>{/if}{#if r.refill}<span class="ml-1.5 inline-flex items-center gap-1 rounded border border-amber-500/50 bg-amber-500/10 px-1.5 py-0.5 text-xs font-medium text-amber-800"><ArrowRightLeft class="size-3"/>Refill ready</span>{/if}{#if kind==='orders'&&r.invoiceIds?.length&&!r.convertedId}<span class='ml-1.5 rounded border px-1.5 py-0.5 text-xs font-medium'>Part invoiced</span>{/if}{#if isAffiliate(r)}<span class='ml-1.5 rounded border px-1.5 py-0.5 text-xs font-medium'>Affiliate</span>{/if}{#if isSelfEmployee(r)}<span class='ml-1.5 rounded border px-1.5 py-0.5 text-xs font-medium'>Company</span>{/if}<div class="label">{sub(r)}</div></div></div></td>
  {#if kind==='customers'}<td>{#if r.phones.length}{r.phones.join(', ')}{:else}<span class="text-destructive">No phone</span>{/if}</td><td class="max-w-64 truncate">{r.address||'—'}</td>{#if !imit}<td class="num"><Owed value={fineOf(r,metal)} format={grams} amount="text-base"/></td>{/if}<td class="num"><Owed value={balance(r)} format={money}/></td><td><CreditScore score={r.credit??creditScore(r.id,store.records,undefined,metal)} compact/></td>
  {:else if kind==='employees'}<td>{r.phones.join(', ')||'—'}</td><td class="max-w-64 truncate">{r.address||'—'}</td><td class="num"><Owed value={balance(r)} format={money}/></td>{#if empWeight}<td class="num"><Owed value={fineOf(r,metal)} format={grams}/></td>{/if}
  {:else if kind==='products'}<td><div class="flex items-center gap-1.5">{#if r.category&&categoryColor(company,r.category)}<span class="size-2.5 shrink-0 rounded-full" style:background={categoryColor(company,r.category)}></span>{/if}<span>{r.category||'—'}</span>{#if r.category&&trendOf(r.category)}<span class="inline-flex items-center text-emerald-600" title={`Trending: the last 14 days sold ${trendOf(r.category)?.toFixed(1)}× the usual`}><TrendingUp class="size-3.5"/><span class="sr-only">Trending</span></span>{/if}</div><div class="label">{r.hsn?`HSN ${r.hsn}`:''}</div></td><td class="min-w-48">{#each r.stocks as s}<span class={['mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums',s.unfinished&&'border-dashed text-muted-foreground']} title={s.unfinished?'Unfinished goods: off bills until marked finished':undefined}>{imit?qtyLabel(s.weightMg,s.pieces):`${percent(s.touchBps)} · ${grams(s.weightMg)}`}{s.unfinished?' · unfinished':''}</span>{:else}<span class="label">No stock</span>{/each}</td><td class="min-w-32">{#each racksOf(r) as x (x.rack.id)}<a class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums hover:underline" href={`/racks/${x.rack.id}`}>{x.rack.name} · {qtyLabel(x.weightMg,x.pieces)}</a>{:else}<span class="label">None</span>{/each}</td>
   <td class="num">{qtyLabel(stockTotal(r),piecesOf(r.stocks))}</td><td class="num">{money(gramRatePaise(rateUnits.g,r.saleRatePaise))}</td>
  {:else if kind==='racks'}<td>{r.group||'—'}</td><td class="tabular-nums whitespace-nowrap">{r.qrCode}</td><td class="min-w-48">{#each r.rackItems as i}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{i.productName} · {imit?qtyLabel(i.weightMg,i.pieces):`${percent(i.touchBps)} · ${qtyLabel(i.weightMg,i.pieces)}`}</span>{:else}<span class="label">Empty</span>{/each}</td><td class="num">{qtyLabel(r.weightMg,piecesOf(r.rackItems))}{#if lowRack(r)}<div class="label">Low at {grams(rackLimit(r,settings))}</div>{/if}</td>
  {:else}<td>{kind==='expenses'?r.name:r.customerName||'—'}</td><td class="whitespace-nowrap">{dateLabel(kind==='orders'?r.dueDate:r.date)}</td>{#if lined&&!imit}<td class="num">{grams(docFine(r))}</td>{:else if hasWageWeight}<td class="num">{wageWeight(r)?grams(wageWeight(r)):'—'}{#if r.fineMg}<div class="label">Fine</div>{/if}</td>{/if}<td class={['num',kind==='expenses'&&(r.direction==='income'?'text-emerald-700':'text-red-700')]}>{kind==='payments'?paymentParts(r).map(p=>p.short).join(' + '):kind==='expenses'?`${flowSign(r)}${money(r.amountPaise)}`:money(r.amountPaise)}{#if kind==='invoices'&&r.paidPaise>0&&r.status!=='paid'}<div class="label">{money(r.paidPaise)} paid</div>{/if}</td>
   {#if posted}{#each [[r.balance?.beforePaise,r.balance?.beforeFineMg],[r.balance?.afterPaise,r.balance?.afterFineMg]] as [paise,fine]}<td class="num whitespace-nowrap">{#if r.balance}{#if imit}<Owed value={paise??0} format={money}/>{:else}<Owed value={fine??0} format={grams} suffix=" fine"/><div class="label mt-0.5">{owed(paise??0,money)}</div>{/if}{:else}<span class="label">{r.status==='draft'?'Not issued':'—'}</span>{/if}</td>{/each}{/if}{/if}
  <td>{#if !['customers','products','racks'].includes(kind)||['low','over','near'].includes(statusOf(r))}<Status value={statusOf(r)}/>{:else}<span class="label">{kind==='products'?'In stock':''}</span>{/if}{@render touchMark(r)}{#if kind==='products'&&store.holdOf(r)}<div class="mt-1"><OnHold hold={store.holdOf(r)} stock={{mg:stockTotal(r),pcs:piecesOf(r.stocks)}}/></div>{/if}{#if kind==='customers'&&statusOf(r)!=='active'}<div class="label tabular-nums">{limitRoom(usesOf(r)[0])}</div>{/if}</td>
  <td class="no-print"><div class="flex justify-end gap-0.5">
   {#if lowTab&&writable}<Button size="sm" href={`${view(r)}?fill=1`}><PackagePlus data-icon="inline-start"/>Fill</Button>{/if}
   <a data-slot="button" class={rowButton} href={view(r)} aria-label={`View ${r.code}`} title="View">{@render viewIcon()}</a>
   {#if writable&&canEdit(r)}<a data-slot="button" class={rowButton} href={`${view(r)}/edit`} aria-label={`Edit ${r.code}`} title="Edit">{@render editIcon()}</a>{:else}<button type="button" data-slot="button" class={rowButton} disabled aria-label={`${r.code} cannot be edited`} title={writable?editLock(r):'Your role cannot edit'}>{@render editIcon()}</button>{/if}
   {#if writable&&canDelete(r)}<button type="button" data-slot="button" class={rowButton} aria-label={`Delete ${r.code}`} title="Delete" onclick={()=>deleting=r}>{@render deleteIcon()}</button>{:else}<button type="button" data-slot="button" class={rowButton} disabled aria-label={`${r.code} cannot be deleted`} title={writable?deleteLock(r):'Your role cannot delete'}>{@render deleteIcon()}</button>{/if}
   {#if kind==='racks'}<button type="button" data-slot="button" class={rowButton} aria-label={`Print the label of ${r.name}`} title="Print label" onclick={()=>printRackSheets([r],records).catch(e=>toast.error((e as Error).message))}>{@render printIcon()}</button>
   {:else}<a data-slot="button" class={rowButton} href={`${view(r)}?print=1`} aria-label={`Print ${r.code}`} title="Print">{@render printIcon()}</a>{/if}
  </div></td>
 </tr>{/each}
 </tbody></Table.Root></TableMenu>
 {:else}<div class="grid justify-items-center gap-3 px-4 py-12 text-center"><p class="font-medium">{lowTab&&!query?'No racks are low':query||filter!=='all'||(kind==='products'&&catTab!=='all')||(hasPeriod&&period!=='all')?'No matching records':kind==='expenses'?`No entries in ${flowMonth?monthName(flowMonth):yearName(flowYear)}`:`No ${label} yet`}</p>{#if writable&&!query&&!lowTab&&filter==='all'&&!(kind==='products'&&catTab!=='all')&&!(hasPeriod&&period!=='all')}<Button href={`/${kindPath(kind)}/new${kind==='orders'&&orderSide==='sent'?'?type=purchase':''}`}><Plus data-icon="inline-start"/>{kind==='orders'&&orderSide==='sent'?'New purchase order':'Add the first one'}</Button>{/if}</div>{/if}
</div>{/if}
{#if kind==='orders'&&orderSide==='sent'}{/if}
<div class="no-print mt-3 flex flex-wrap items-center justify-between gap-2"><span class="label">{count?`${(shown-1)*size+1}–${Math.min(shown*size,count)} of ${count}`:'0 records'}</span><div class="flex gap-2"><Button variant="outline" size="sm" disabled={shown===1} onpointerenter={()=>ahead(shown-1)} onclick={()=>page=shown-1}>Previous</Button><Button variant="outline" size="sm" disabled={shown*size>=count} onpointerenter={()=>ahead(shown+1)} onclick={()=>page=shown+1}>Next</Button></div></div>
{/if}
{/if}
<Dialog.Root open={!!deleting} onOpenChange={o=>{if(!o)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {deleting?.code}?</Dialog.Title><Dialog.Description>{deleting?.name||deleting?.customerName} disappears from lists but stays saved, with its history, in the activity log.{kind==='commodities'&&deleting?.direction!=='check'?' Its weight comes off (or back into) metal stock.':''}{deleting&&isPosted(deleting)?' What it posted is reversed: stock, the party balance and, for a fine payment, metal stock.':''}{kind==='works'||kind==='wages'?' The employee’s balance moves back.':''}</Dialog.Description></Dialog.Header><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>deleting=null}>Keep</Button><Button variant="destructive" disabled={deleteBusy} onclick={confirmDelete}>{deleteBusy?'Deleting…':'Delete'}</Button></div></Dialog.Content></Dialog.Root>
<!-- Ticked racks or works are deleted after one confirmation that lists them. -->
<Dialog.Root bind:open={bulkOpen}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {chosenRows.length} {kind==='works'?'work':'rack'}{chosenRows.length===1?'':'s'}?</Dialog.Title><Dialog.Description>{#if kind==='works'}They disappear from lists but stay saved, with their history, in the activity log. Each employee’s balance moves back by the work’s amount, {money(chosenRows.reduce((t,r)=>t+r.amountPaise,0))} in all. This cannot be undone from here.{:else}They disappear from lists but stay saved in the activity log. Product stock stays as it is.{/if}</Dialog.Description></Dialog.Header>
 <ul class="label max-h-48 overflow-y-auto">{#each chosenRows as r (r.id)}<li>{#if kind==='works'}{r.code} · {r.customerName||'—'} · {dateLabel(r.date)} · {money(r.amountPaise)}{:else}{r.name} · {r.code}{r.rackItems.length?` · holds ${grams(r.weightMg)}`:''}{/if}</li>{/each}</ul>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>bulkOpen=false}>Keep</Button><Button variant="destructive" disabled={deleteBusy} onclick={confirmBulk}>{deleteBusy?'Deleting…':`Delete ${chosenRows.length}`}</Button></div></Dialog.Content></Dialog.Root>
{#if editOpen}<ProductBulkEdit bind:open={editOpen} rows={picked} categories={store.categories} save={saveBulk}/>{/if}
{#if catalogRows}<CatalogEdit bind:open={()=>!!catalogRows,v=>{if(!v)catalogRows=null}} rows={catalogRows} save={saveBulk}/>{/if}
{#if groupOpen}<GroupForm bind:open={groupOpen} {kind} {...groupStart} rows={sideAll} save={saveBulk}/>{/if}
{#if kind==='commodities'}<Dialog.Root bind:open={statementOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-4xl"><Dialog.Header><Dialog.Title>Metal stock statement</Dialog.Title><Dialog.Description>Fine {metal.toLowerCase()} added and removed, with the running balance.</Dialog.Description></Dialog.Header><MetalStatement {company} {records} {metal}/></Dialog.Content></Dialog.Root>{/if}
{#if kind==='works'||kind==='employees'}<WorkTemplates {store} bind:open={templatesOpen} {writable}/>{/if}
{#if slipsOpen}<PaySlips bind:open={slipsOpen} {store}/>{/if}
{#if converting}{#key converting.id}<OrderConvert {store} order={converting} bind:open={convertOpen}/>{/key}{/if}
