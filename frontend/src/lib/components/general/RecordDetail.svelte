<script lang="ts">
 import { rateSaid, rateUnits, workShown } from '$lib/rateunit.svelte';
 import { onMount, untrack } from 'svelte';
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import AesAccept from './AesAccept.svelte';
 import SendDocument from './SendDocument.svelte';
 import { billStatus, customerDues } from '$lib/algorithms';
 import { viewImages } from '$lib/imageview.svelte';
 import { qrUrl } from '$lib/codes';
 import { Tabs } from 'bits-ui';
 import { slideMark } from '$lib/slidemark';
 import { Barcode, BadgeCheck, Check, ChevronDown, Truck, Mail, MapPin, Network, ShieldCheck, StickyNote, ArrowRight, ArrowDownLeft, ArrowRightLeft, Banknote, PackageMinus, PackagePlus, Pencil, Phone, Trash2, Download, BookOpen, FileDown, Printer, MessageSquare, FileStack, Plus, Scale, Hammer, Handshake, ReceiptText, Zap, Ellipsis, Tag, QrCode, ImagePlus, Warehouse, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import Status from './Status.svelte';
 import OnHold, { holdDocs } from './OnHold.svelte';
 import PriorityBadge from './PriorityBadge.svelte';
 import Combobox from './Combobox.svelte';
 import ScanPanel from './ScanPanel.svelte';
 import BalanceChange from './BalanceChange.svelte';
 import FineActivity from '../commodities/FineActivity.svelte';
 import ProductEstimates from '../commodities/ProductEstimates.svelte';
 import LineTable from './LineTable.svelte';
 import TouchCard from '../commodities/TouchCard.svelte';
 import GoToRack from './GoToRack.svelte';
 import TableMenu from './TableMenu.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import StockShortages from './StockShortages.svelte';
 import { stockShortages } from '$lib/stockcheck';
 import PayDialog from './PayDialog.svelte';
 import WorkTable from './WorkTable.svelte';
 import PaySlips from './PaySlips.svelte';
 import SettleDialog from './SettleDialog.svelte';
 import Settlements from './Settlements.svelte';
 import CreditScore from './CreditScore.svelte';
 import ProcessJobs from './ProcessJobs.svelte';
 import ProductDies from './ProductDies.svelte';
 import OrderConvert from './OrderConvert.svelte';
 import OrderFiles from './OrderFiles.svelte';
 import OrderSteps from './OrderSteps.svelte';
 import Owed from './Owed.svelte';
 import LimitBars from './LimitBars.svelte';
 import LimitsDialog from './LimitsDialog.svelte';
 import RackRefill, { type RackRefillInfo } from './RackRefill.svelte';
 import ProductBills from './ProductBills.svelte';
 import { Skeleton } from '$lib/components/ui/skeleton';

 import * as Dialog from '$lib/components/ui/dialog';
 import type { Scan } from '$lib/scan';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { api, racksLean, searchRecords, type Reply } from '$lib/api';
 import ScaleBar from './ScaleBar.svelte';
 import { scale } from '$lib/scale.svelte';
 import { apiLabels, instantApiLabel, instantProduct, instantOff } from '$lib/printroute';
 import { askPrintOptions } from '$lib/printoptions.svelte';
 import PrintMenuButton from './PrintMenuButton.svelte';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import { go, pageMemory, route } from '$lib/router.svelte';
 import { downloadBarcode, downloadQr, printBarcodeLabels, printLabels, productLabel, printRackSheets, getLabelSize, touchCode } from '$lib/labels';
 import { unitWeight, canRead, categoryPrice, countsPieces, stockCost, bagWeight, blankRecord, normalize, invoiceSign, wageNote, wageWeight, unitOf, mgPer, toUnit, fromUnit, unitStep, unitRate, shownUnit, cutKgPaise, gramRatePaise, partyTypeLabels, partyTypeOf, plays, limitsTitle, limitState, limitUses, oldestFirst, ownText, ownPaise, money, grams, signedGrams, today, percent, dateLabel, stockTotal, isLow, isLowRack, settingsOf, imageSrc, fineLabel, fineOf, metalStock, owed, invoiceTypes, taxLabel, gstRows, byRangeGroup, rangeViews, viewRange, inRange, groupPath, groupRangeLabel, isShort, lineStyle, billPaid, retailPaid, notesLabel, paymentParts, partsOf, payModes, kindLabels, kindPath, canEdit, canDelete, editLock, deleteLock, isPosted, printsPDF, workCell, workTypeOf, workLabel, isAffiliate, isSelfEmployee, isCommission, affRuleLabel, processStatuses, processRows, processHref, stepEmployees, workProcess, canWrite, creditScore, marginTotals, employeeCostTotals, outputUnits, amountOf, isImitation, piecesOf, qtyLabel, stockChip, rackHolds, rackQtyLabels, rackQtyOf, hasDeliverySlip, hasFeature, categoryColor, rangeTypeLabels, rangeTypeOf, weightRangeText, type Audit, type ERPRecord, type Company, type Kind, type LabelBatch, type Metal, type ProductLabel, type ProductLabelSummary, type Stock, type WeightRange } from '$lib/types';
 import { withPDF } from '$lib/waiting.svelte';
 type Action='issue'|'convert'|'stock'|'finish'|'shift'|'status'|'archive';
 let {record:r,records,company,metal,busy,writable,action,statement,comment,pay,store,settleable,settle}:{record:ERPRecord;records:ERPRecord[];company:Company;metal:Metal;busy:boolean;writable:boolean;action:(action:Action,body?:unknown)=>Promise<void>;statement:()=>void;comment:(r:ERPRecord,text:string)=>Promise<unknown>;pay:(payment:ERPRecord)=>Promise<unknown>;store:WorkspaceStore;settleable:boolean;settle:(party:ERPRecord)=>Promise<unknown>}=$props();
 // records: what the page reads (store.near): the record, its party and cut rows of what it shows beside it. page: the server's answer
 // with the sums of the records it does not send; not there yet for a moment on a record already in memory, and until then nothing
 // that hangs on it shows a figure.
 let page=$derived(store.page?.record.id===r.id?store.page:null);
 // Lists a picker here goes through load when it is opened, not with the page.
 const need=(kinds:Kind[])=>store.need(kinds).catch(e=>{toast.error((e as Error).message)});
 // A product's page prints its QR code or barcode; Generate Barcode lives on its own page (/products/:id/generate-code).
 // Redirect legacy ?label=1 links to that page.
 $effect(()=>{if(r.kind==='products'&&route.query.get('label')){const t=Number(route.query.get('touch'))||0;go(`/products/${r.id}/generate-code${t?`?touch=${t}`:''}`,true)}});
 // Print QR code / Download QR code on a product ask which touch first (or the whole product); a touch's code carries it
 // (labels.ts touchCode), so scanning it in Search opens this page with that touch alone (?touch=).
 let codeAsk=$state<''|'print'|'download'>('');let codeType=$state<'qr'|'barcode'>('qr');
 async function codeFor(touch?:number){const how=codeAsk;codeAsk='';error='';try{const label=productLabel(r,touch),file=`${r.qrCode||r.code}${touch?`-${(touch/100).toFixed(2)}`:''}`;
  if(how==='print')await (codeType==='qr'?printLabels:printBarcodeLabels)([label]);else await (codeType==='qr'?downloadQr:downloadBarcode)(r,touchCode(r,touch),file)}catch(e){error=(e as Error).message}}
 let onlyTouch=$derived(r.kind==='products'?Number(route.query.get('touch'))||0:0);
 let shownStocks=$derived(onlyTouch?r.stocks.filter(x=>x.touchBps===onlyTouch):r.stocks);
 // Finished stock goes on bills; unfinished stock (still being made) is listed apart, under Unfinished goods.
 let finishedStocks=$derived(shownStocks.filter(x=>!x.unfinished));let unfinishedStocks=$derived(shownStocks.filter(x=>x.unfinished));
 // A touch's whole stock taken off at once (a line entered by mistake): the same stock change as Adjust stock, with its reason. Every
 // rack holding it gives it up too, and the question names them.
 function deleteTouch(s:Stock){const at=imit?'':` at ${percent(s.touchBps)}`,on=racks.filter(x=>x.touchBps===s.touchBps).map(x=>`${x.rack.name} (${qtyLabel(x.weightMg,x.pieces??0)})`);
  if(!confirm(`Delete all ${qtyLabel(s.weightMg,s.pieces??0)} of ${r.name}${at}?${on.length?` It also comes off ${on.length===1?'rack':'racks'} ${on.slice(0,6).join(', ')}${on.length>6?` and ${on.length-6} more`:''}.`:''}`))return;
  run('stock',{delta:-s.weightMg,pieces:-(s.pieces??0),touchBps:s.touchBps,reason:`Deleted the stock${at}`})}
 // Opens the stock form on a row's touch, from its menu, with the weight (or the pieces) ready to type.
 function openAdjust(s:Stock,out:boolean){adjTouch=s.touchBps/100;adjOut=out;adjWeight=adjPieces=adjFrom=undefined;stockOpen=true;setTimeout(()=>focusInput(imit?'adjust-pieces':'adjust-weight'),60)}
 // Right-click a stock row (long-press on a phone): change that stock, or print its code.
 const stockMenu=(s:Stock):MenuList=>{const t=imit?undefined:s.touchBps;return [
  writable&&{label:'Remove some…',icon:PackageMinus,run:()=>openAdjust(s,true)},
  writable&&{label:'Add more…',icon:PackagePlus,run:()=>openAdjust(s,false)},
  writable&&{label:s.unfinished?'Mark finished (goes on bills)':'Mark unfinished (off bills)',icon:Hammer,run:()=>markFinished(s,!!s.unfinished)},
  {label:'Print QR code',icon:QrCode,separator:true,run:()=>printLabels([productLabel(r,t)]).catch(e=>error=(e as Error).message)},
  {label:'Print barcode',icon:Barcode,run:()=>printBarcodeLabels([productLabel(r,t)]).catch(e=>error=(e as Error).message)},
  {label:'Generate Barcode',icon:Tag,href:`/products/${r.id}/generate-code${t?`?touch=${t}`:''}`},
  writable&&{label:imit?'Delete all of this stock':`Delete all ${percent(s.touchBps)} stock`,icon:Trash2,danger:true,separator:true,run:()=>deleteTouch(s)}]};
 const markFinished=(s:Stock,finished:boolean)=>run('finish',{touchBps:s.touchBps,finished});
 // Rack lines name their product as it is now: a product renamed after it went on the rack shows its new name.
 let productNames=$derived(new Map(records.filter(x=>x.kind==='products').map(x=>[x.id,x.name])));
 const liveName=(id:string,was:string)=>productNames.get(id)||was;
 let qr=$state('');let stockOpen=$state(false);let archiveOpen=$state(false);let error=$state('');let pdfBusy=$state(false);let sending=$state(false);let commentText=$state('');
 let imgUploading=$state(false);let imgProgress=$state('');
 async function uploadProductImages(e:Event){
  const input=e.currentTarget as HTMLInputElement;
  const files=[...(input.files??[])].slice(0,Math.max(0,8-r.images.length));
  input.value='';
  if(!files.length||!store||imgUploading)return;
  imgUploading=true;error='';
  const uploaded:string[]=[];
  try{
   for(let i=0;i<files.length;i++){
    imgProgress=`${i+1} / ${files.length}`;
    uploaded.push(await store.addImage(files[i]));
   }
   await store.update({...r,images:[...r.images,...uploaded]});
   toast.success(uploaded.length===1?'Photo uploaded':`${uploaded.length} photos uploaded`);
  }catch(err){toast.error((err as Error).message||'Could not upload image')}finally{imgUploading=false;imgProgress=''}
 }
 async function removeProductImage(idx:number){
  if(!store||imgUploading)return;
  imgUploading=true;
  try{await store.update({...r,images:r.images.filter((_,i)=>i!==idx)});toast.success('Photo removed')}
  catch(err){toast.error((err as Error).message)}finally{imgUploading=false}
 }
 // Come back to (Back), the page opens on the tab it was left on.
 const memory=pageMemory<{productView:string;rackView:string;partyView:string}>('record'),was=memory.was;
 let productView=$state(was?.productView??'overview');let stockHistory=$state<Audit[]>([]);let historyBusy=$state(false);let historyError=$state('');
 let labelSummary=$state<ProductLabelSummary>({productId:'',total:{pieces:0,netMg:0},ranges:{}});let labelsBusy=$state(false);
 let rangeOpenId=$state('');let rangeLabels=$state<ProductLabel[]>([]);let rangeListBusy=$state(false);let selectedRangeIds=$state<string[]>([]);
 function loadLabelSummary(){if(r.kind!=='products')return;labelsBusy=true;api<{data:ProductLabelSummary}>(`/labels/summary?productId=${encodeURIComponent(r.id)}`).then(res=>{labelSummary=res.data??{productId:r.id,total:{pieces:0,netMg:0},ranges:{}}}).catch(()=>{labelSummary={productId:r.id,total:{pieces:0,netMg:0},ranges:{}}}).finally(()=>{labelsBusy=false})}
 async function toggleRangeLabels(rid:string){if(rangeOpenId===rid){rangeOpenId='';rangeLabels=[];selectedRangeIds=[];return}rangeOpenId=rid;selectedRangeIds=[];rangeListBusy=true;try{const res=await api<{data:ProductLabel[]}>(`/labels?productId=${encodeURIComponent(r.id)}&rangeId=${encodeURIComponent(rid)}&limit=200`);rangeLabels=res.data??[]}catch{rangeLabels=[]}finally{rangeListBusy=false}}
 async function removeRangeLabel(item:ProductLabel){try{await api(`/labels/${encodeURIComponent(item.id)}`,'DELETE');rangeLabels=rangeLabels.filter(x=>x.id!==item.id);selectedRangeIds=selectedRangeIds.filter(x=>x!==item.id);loadLabelSummary();toast.success(`Removed ${item.tag}`)}catch(e){toast.error((e as Error).message)}}
 async function removeSelectedRangeLabels(){if(!selectedRangeIds.length)return;try{const res=await api<{message:string}>('/labels/remove','POST',{productId:r.id,ids:selectedRangeIds});const gone=new Set(selectedRangeIds);rangeLabels=rangeLabels.filter(x=>!gone.has(x.id));selectedRangeIds=[];loadLabelSummary();toast.success(res.message||'Removed selected labels')}catch(e){toast.error((e as Error).message)}}
 $effect(()=>{const id=r.id,rev=r.rev,kind=r.kind;if(kind!=='products')return;let gone=false;labelsBusy=true;api<{data:ProductLabelSummary}>(`/labels/summary?productId=${encodeURIComponent(id)}`).then(res=>{if(!gone&&r.id===id&&r.rev===rev)labelSummary=res.data??{productId:id,total:{pieces:0,netMg:0},ranges:{}}}).catch(()=>{if(!gone)labelSummary={productId:id,total:{pieces:0,netMg:0},ranges:{}}}).finally(()=>{if(!gone)labelsBusy=false});return()=>{gone=true}});
 let weightRangeRows=$derived.by(()=>{if(r.kind!=='products')return[];const ranges=r.weightRanges??[];const counts=labelSummary.ranges??{};const groups=ranges.map(w=>({range:w,pieces:counts[w.id]?.pieces??0,netMg:counts[w.id]?.netMg??0}));const other=counts._other;return other?.pieces?[...groups,{range:{id:'_other',name:'Other weights',minMg:0,maxMg:0} as WeightRange,pieces:other.pieces,netMg:other.netMg}]:groups});
 let productBatches=$state<LabelBatch[]>([]);let batchesBusy=$state(false);let openBatchId=$state('');let openBatchLabels=$state<ProductLabel[]>([]);let openBatchBusy=$state(false);let selectedBatchLblIds=$state<string[]>([]);let editBatchLblId=$state('');let editBatchGross=$state<number|undefined>();let editBatchBag=$state<number|undefined>();let editBatchSize=$state('');let editBatchLblBusy=$state(false);
 $effect(()=>{const id=r.id,rev=r.rev,kind=r.kind,tab=productView;if(kind!=='products'||tab!=='batches')return;let gone=false;batchesBusy=true;api<{data:LabelBatch[]}>(`/labels/batches?productId=${encodeURIComponent(id)}`).then(res=>{if(!gone&&r.id===id&&r.rev===rev)productBatches=res.data??[]}).catch(()=>{if(!gone)productBatches=[]}).finally(()=>{if(!gone)batchesBusy=false});return()=>{gone=true}});
 let batchesByTouch=$derived.by(()=>{const groups=new Map<number,LabelBatch[]>();for(const b of productBatches){const list=groups.get(b.touchBps)??[];list.push(b);groups.set(b.touchBps,list)}return [...groups.entries()].sort((a,b)=>b[0]-a[0])});
 async function toggleProductBatch(bid:string){if(openBatchId===bid){openBatchId='';openBatchLabels=[];selectedBatchLblIds=[];editBatchLblId='';return}openBatchId=bid;selectedBatchLblIds=[];editBatchLblId='';openBatchBusy=true;try{const res=await api<{data:{batch:LabelBatch;labels:ProductLabel[]}}>(`/labels/batches/${encodeURIComponent(bid)}`);openBatchLabels=res.data?.labels??[]}catch{openBatchLabels=[]}finally{openBatchBusy=false}}
 async function toggleBatchFinished(b:LabelBatch){try{const next=!b.notFinished;await api(`/labels/batches/${encodeURIComponent(b.id)}`,'PATCH',{notFinished:next});productBatches=productBatches.map(x=>x.id===b.id?{...x,notFinished:next}:x);toast.success(next?'Marked as not finished product':'Marked as finished product')}catch(e){toast.error((e as Error).message)}}
 function startEditDetailLabel(lbl:ProductLabel){editBatchLblId=lbl.id;editBatchGross=toUnit(lbl.grossMg||lbl.netMg,wUnit);editBatchBag=lbl.bagMg?toUnit(lbl.bagMg,wUnit):0;editBatchSize=lbl.size??''}
 async function saveDetailBatchLabel(b:LabelBatch,lbl:ProductLabel){if(editBatchLblBusy)return;const gMg=fromUnit(editBatchGross,wUnit),bMg=fromUnit(editBatchBag,wUnit),nMg=Math.max(0,gMg-bMg);if(nMg<=0){toast.error('Net weight must be greater than zero');return}editBatchLblBusy=true;try{const res=await api<{data:ProductLabel}>(`/labels/${encodeURIComponent(lbl.id)}`,'PATCH',{grossMg:gMg,bagMg:bMg,netMg:nMg,size:editBatchSize.trim()});const updated=res.data;const delta=updated.netMg-lbl.netMg;openBatchLabels=openBatchLabels.map(x=>x.id===lbl.id?updated:x);productBatches=productBatches.map(x=>x.id===b.id?{...x,totalNetMg:Math.max(0,x.totalNetMg+delta)}:x);editBatchLblId='';loadLabelSummary();toast.success('Label updated')}catch(e){toast.error((e as Error).message)}finally{editBatchLblBusy=false}}
 async function deleteDetailBatchLabels(b:LabelBatch,ids:string[]){if(!ids.length)return;try{const res=await api<{message:string}>('/labels/remove','POST',{productId:r.id,ids});const idSet=new Set(ids);const remNet=openBatchLabels.filter(x=>idSet.has(x.id)).reduce((s,x)=>s+x.netMg,0);openBatchLabels=openBatchLabels.filter(x=>!idSet.has(x.id));selectedBatchLblIds=selectedBatchLblIds.filter(x=>!idSet.has(x));productBatches=productBatches.map(x=>x.id===b.id?{...x,labelCount:openBatchLabels.length,totalNetMg:Math.max(0,x.totalNetMg-remNet)}:x);loadLabelSummary();toast.success(res.message||'Deleted labels')}catch(e){toast.error((e as Error).message)}}
 async function removeProductBatch(b:LabelBatch){try{await api(`/labels/batches/${encodeURIComponent(b.id)}`,'DELETE');productBatches=productBatches.filter(x=>x.id!==b.id);if(openBatchId===b.id){openBatchId='';openBatchLabels=[];selectedBatchLblIds=[]}loadLabelSummary();toast.success(`Batch ${b.name} deleted`)}catch(e){toast.error((e as Error).message)}}
 $effect(()=>{const id=r.id,rev=r.rev,kind=r.kind,tab=productView;if(kind!=='products'||tab!=='history')return;let gone=false;historyBusy=true;historyError='';api<{data:Audit[]}>(`/audit?entity=products&recordId=${encodeURIComponent(id)}&action=${encodeURIComponent('adjusted stock')}&limit=200`).then(res=>{if(!gone&&r.id===id&&r.rev===rev)stockHistory=res.data}).catch(e=>{if(!gone)historyError=(e as Error).message}).finally(()=>{if(!gone)historyBusy=false});return()=>{gone=true}});
 // An employee's pay slip (works since their last payment, what is to pay), on the printer of their choice.
 let slipOpen=$state(false);
 // A retail bill's save lands here with ?pay=1 to take its payment.
 let payOpen=$state(false);
 $effect(()=>{if(route.query.has('pay')){payOpen=r.amountPaise>r.paidPaise;go(route.path,true)}});
 let paid=$derived(r.kind==='invoices'?billPaid(r,records):r.kind==='retail'?retailPaid(r):undefined);
 // What the party's payments settled on this invoice, linked or not (settle.rs: exact match, then oldest first).
 let settled=$derived(r.kind==='invoices'?page?.sums.settled:undefined);
 // A retail bill's payments are on the bill; one entered by mistake is taken back here, and the bill owes it again.
 let unpaying=$state('');
 async function unpay(id:string){unpaying=id;try{toast.success((await store.unpayRetail(r,id)).message)}catch(e){toast.error((e as Error).message)}finally{unpaying=''}}
 // Rack "Add stock": pick the product by name search, a typed or scanned barcode, or the camera; then touch and weight.
 let addOpen=$state(false);let pickId=$state('');let scanTouch=$state<number|undefined>();let scanWeight=$state<number|undefined>();let scanPieces=$state<number|undefined>();let scanDone=$state('');let placeOnly=$state(false);
 // The low rack alert's Fill lands here with ?fill=1.
 $effect(()=>{if(route.query.has('fill')){addOpen=writable;go(route.path,true)}});
 $effect(()=>{if(addOpen)untrack(()=>void need(['products','racks']))});
 let settings=$derived(settingsOf(company));
 // Rack and stock weights are typed in the record's metal's unit (Settings → Metals), g or kg; records keep milligrams.
 let wUnit=$derived(unitOf(settings,r.metal));
 // An imitation metal (Brass) has no touch or fine: stock and racks show weight and pieces. A customer's page is in the metal the app works in.
 let imit=$derived(isImitation(settings,r.metal||metal));
 // The rows the stock tables' right-click menu counts: as they are listed, finished stock before unfinished.
 let menuStocks=$derived(imit?shownStocks:[...finishedStocks,...unfinishedStocks]);
 // What a product costs a gram (a piece when its metal counts in pieces): its purchase rate, or its category's default price.
 let costRate=$derived(r.kind==='products'?r.purchaseRatePaise||categoryPrice(store.categoryPrices,r.category):0);
 let costPer=$derived(countsPieces(settings,r.metal||metal)?'pc':'g');
 // A customer's dues in the working metal, checked as Settings → Notifications → Customer dues checks them.
 let dues=$derived(r.kind==='customers'&&page?customerDues(r,page.sums.metals?.[metal],metal,{days:settings.dueAlert?settings.dueDays??30:0,minPaise:settings.dueMinPaise??0,minFineMg:settings.dueMinFineMg??0}):undefined);
 // A rack counts weight, pieces or both (on a precious metal, pieces are the rack's own count; stock is weight at a touch).
 let holds=$derived(rackHolds(r,imit));
 // Products scanned while one is still being entered wait their turn.
 let scanQueue=$state<string[]>([]);
 // Rack "Shift stock": one line of this rack, all or part of its weight, to another rack.
 let shiftOpen=$state(false);$effect(()=>{if(shiftOpen)untrack(()=>void need(['racks']))});
 let shiftLine=$state(0);let shiftWeight=$state<number|undefined>();let shiftPieces=$state<number|undefined>();let shiftTo=$state('');
 let shiftItem=$derived(r.rackItems[shiftLine]);
 // A rack lists its stock line by line (Single), by its products' range groups (Group wise), what can refill it (Re-fill), or its history.
 type RackHistoryProduct={productId:string;productName:string;productCode?:string;touchBps:number;inRackNow:boolean;currentWeightMg:number;currentPieces:number;lastWeightMg:number;lastPieces:number;lastAction:string;lastDetail:string;lastAt:string};
 type RackHistoryDelta={productId:string;productName:string;touchBps:number;beforeWeightMg:number;afterWeightMg:number;deltaWeightMg:number;beforePieces:number;afterPieces:number;deltaPieces:number};
 type RackHistoryEvent={id:string;at:string;actor:string;actorRole?:string;action:string;detail:string;items?:RackHistoryDelta[]};
 let rackView=$state(was?.rackView??'single');
 let rackHistory=$state<{products:RackHistoryProduct[];events:RackHistoryEvent[]}>({products:[],events:[]});
 let rackHistoryBusy=$state(false);let rackHistoryError=$state('');
 $effect(()=>{const id=r.id,rev=r.rev,kind=r.kind,tab=rackView;if(kind!=='racks'||tab!=='history')return;let gone=false;rackHistoryBusy=true;rackHistoryError='';api<{data:{products:RackHistoryProduct[];events:RackHistoryEvent[]}}>(`/records/racks/${encodeURIComponent(id)}/history`).then(res=>{if(!gone&&r.id===id&&r.rev===rev)rackHistory=res.data??{products:[],events:[]}}).catch(e=>{if(!gone)rackHistoryError=(e as Error).message}).finally(()=>{if(!gone)rackHistoryBusy=false});return()=>{gone=true}});
 let grouped=$derived(r.kind==='racks'?byRangeGroup(r.rackItems,i=>i.touchBps,company,r.metal):[]);
 // What the temporary racks can refill on a normal rack (RackRefill.svelte): on top of its page once the whole rack is low, and at any
 // time in its Re-fill tab. Asked again after a save here or a live change of the records.
 let rackRefill=$state.raw<RackRefillInfo|null>(null);let refillable=$derived(r.kind==='racks'&&!r.temp&&!r.box);
 $effect(()=>{void r.rev;void store.changes.records;const id=r.id;if(!refillable){rackRefill=null;return}let gone=false;
  api<Reply<RackRefillInfo>>(`/records/racks/${encodeURIComponent(id)}/refill`).then(res=>{if(!gone)rackRefill=res.data}).catch(()=>{if(!gone)rackRefill=null});
  return()=>{gone=true}});
 // The range groups a product is in, each with this product's stock in its range and the whole group's.
 let ownRanges=$derived(r.kind==='products'?rangeViews(company,records,r.metal).filter(v=>(v.group.productIds??[]).includes(r.id)):[]);
 // A rack's lines move only to another rack of its metal.
 let otherRacks=$derived(r.kind==='racks'?records.filter(x=>x.kind==='racks'&&x.id!==r.id&&x.metal===r.metal).map(x=>({value:x.id,label:x.name,hint:`${x.code} · ${qtyLabel(x.weightMg,piecesOf(x.rackItems))}`,text:`${x.name} ${x.code} ${x.qrCode}`,exact:[x.qrCode,x.code]})):[]);
 let party=$derived(r.balance?records.find(x=>x.id===r.customerId):undefined);
 let fine=$derived(fineLabel(r.lines));
 // What the bill's goods weigh without their bags, in the unit its lines are shown in (LineTable).
 let netShown=$derived.by(()=>{const mg=r.lines.reduce((s,l)=>s+(l.netWeightMg||0),0);return mg?unitWeight(mg,lineStyle(r)==='full'?unitOf(settings,r.metal):'g'):''});
 let racks=$derived(r.kind==='products'?(records??[]).filter(x=>x.kind==='racks'&&x.metal===r.metal).flatMap(rack=>(rack?.rackItems??[]).filter(i=>i.productId===r.id).map(i=>({rack,...i}))).sort((a,b)=>a.rack.name.localeCompare(b.rack.name)||b.touchBps-a.touchBps):[]);
 let onRacks=$derived(racks.reduce((s,x)=>s+x.weightMg,0));let onRackPieces=$derived(piecesOf(racks));
 // A customer's balance is the working metal's: another metal's bills never show here.
 let balance=$derived(r.kind==='customers'?amountOf(r,metal):0);
 // A customer's fine in the working metal, and their limits at this balance, the fullest first (they warn only).
 let fineNow=$derived(r.kind==='customers'?fineOf(r,metal):0);
 let limitsNow=$derived(r.kind==='customers'?limitUses(r,metal,balance,imit?0:fineNow):[]);
 let limitNow=$derived(limitState(limitsNow));let limitsOpen=$state(false);
 const initials=(name:string)=>name.split(/\s+/).filter(Boolean).slice(0,2).map(w=>w[0]).join('').toUpperCase()||'?';
 let subtotal=$derived(r.lines.reduce((s,x)=>s+x.amountPaise,0));
 let hasLines=$derived(['invoices','retail','estimates','orders'].includes(r.kind)&&r.lines.length>0);
 // The products of a purchase or a sales return, ticked in its lines, go on a temporary or normal rack. A Pending invoice only notes
 // the rack, its touch as it is; a confirmed one moves the stock it brought in there at once (the API's store_on_rack).
 let toRack=$derived(r.kind==='invoices'&&writable&&(invoiceSign[r.type||'sales']??1)<0);
 let rackLines=$state<number[]>([]);let rackBusy=$state(false);
 // The racks to choose from come with the first line ticked, without what they hold: only their names and kinds are read here.
 let leanRacks=$state.raw<ERPRecord[]>([]);let ticked=$derived(rackLines.length>0);
 let billRacks=$derived(toRack?(store.has(['racks'])?records:leanRacks).filter(x=>x.kind==='racks'&&x.metal===r.metal):[]);
 $effect(()=>{void store.refreshed;if(ticked&&!store.has(['racks']))untrack(()=>void racksLean().then(x=>{leanRacks=x}).catch(e=>toast.error((e as Error).message)))});
 // The API takes 100 lines at a time; a longer purchase goes in turns.
 async function goToRack(rack:ERPRecord){rackBusy=true;const all=$state.snapshot(rackLines);
  try{for(let i=0;i<all.length;i+=100){const res=await store.after(api<Reply>(`/records/invoices/${r.id}/rack`,'POST',{lines:all.slice(i,i+100),rackId:rack.id}));toast.success(res.message)}rackLines=[];rackAll=false}catch(e){toast.error((e as Error).message)}finally{rackBusy=false}}
 // A rack made from the purchase itself (v1.90): every product of it that is saved is ticked, and the new rack takes them. Its
 // name starts as the invoice's code.
 let rackAll=$state(false);let mayRack=$derived(canWrite(store.user?.role??'','racks'));
 let rackable=$derived(toRack&&mayRack&&r.lines.some(l=>l.productId));
 const rackFromBill=()=>{rackLines=r.lines.flatMap((l,i)=>l.productId?[i]:[]);rackAll=true};
 const createRack=async(name:string,temp:boolean)=>normalize((await store.create('racks',{...blankRecord('racks'),name,metal:r.metal,temp})).data);
 $effect(()=>{if(!rackLines.length)rackAll=false});
 let converted=$derived(r.convertedId?records.find(x=>x.id===r.convertedId):undefined);
 let payment=$derived(r.paymentId?records.find(x=>x.id===r.paymentId):undefined);
 // A customer's latest bills and payments in the metal the app works in, and the works of their processes charged to their account.
 const charged=(x:ERPRecord)=>x.kind==='works'&&x.processCustomerId===r.id&&!x.processChargeSettled&&(x.processCustomerAmountPaise??0)>0;
 let activity=$derived(r.kind==='customers'?records.filter(x=>x.metal===metal&&((x.kind==='invoices'||x.kind==='payments')&&x.customerId===r.id&&x.status!=='draft'||charged(x))).sort((a,b)=>(b.date||'').localeCompare(a.date||'')).slice(0,8):[]);
 // A party's page: what is open now, or what Settlement closed. An employee's open work and payments, oldest first.
 let partyView=$state(was?.partyView??'open');let settleOpen=$state(false);
 $effect(()=>memory.keep({productView,rackView,partyView}));
 // A customer's credit score, over the working metal's bills; a product's cost estimates (marginer), its primary version first.
 let credit=$derived(page?page.sums.metals?.[metal]?.credit??creditScore('',[]):undefined);
 let primaryCost=$derived(r.marginers?.find(m=>m.primary)??r.marginers?.[0]);
 // A customer's processes in this metal: the products being made for them (Annex Enterprise's jobs).
 let customerSteps=$derived(r.kind==='customers'?processRows(records).filter(x=>x.step.customerId===r.id&&x.product.metal===metal):[]);
 // A customer's orders not yet fully invoiced, in every metal and oldest due first: what is still to make or hand over to them.
 let openOrders=$derived(r.kind==='customers'?records.filter(x=>x.kind==='orders'&&x.customerId===r.id&&x.status!=='completed'&&x.status!=='cancelled'&&!x.convertedId).sort((a,b)=>(a.dueDate||a.date||'').localeCompare(b.dueDate||b.date||'')):[]);
 // An employee's page lists the process steps given to them (or that their works did), with each job's rates and profit.
 let employeeSteps=$derived.by(()=>{if(r.kind!=='employees')return [];const worked=new Set(records.filter(x=>x.kind==='works'&&x.customerId===r.id&&x.processId).map(x=>x.processId));
  return processRows(records).filter(x=>x.product.metal===metal&&(stepEmployees(x.step).includes(r.id)||worked.has(x.step.id)))});
 // A work on a process: what the customer pays for it and the profit on it (its share of the step, less its amount).
 let workEarned=$derived(r.kind==='works'?workProcess(company,records,r):undefined);
 // A work's product, when the work is linked to one of its processes.
 let workProduct=$derived(r.kind==='works'&&r.processProductId?records.find(x=>x.kind==='products'&&x.id===r.processProductId):undefined);
 // An employee's works and pay come with the page, or are in memory already (from the Employees list).
 let paysIn=$derived(!!page||store.has(['works','wages']));
 const ofEmployee=(kind:string)=>r.kind!=='employees'?[]:oldestFirst(records).filter(x=>x.kind===kind&&x.customerId===r.id).sort((a,b)=>a.date.localeCompare(b.date));
 let works=$derived(ofEmployee('works'));let wages=$derived(ofEmployee('wages'));
 const sum=(rows:ERPRecord[])=>rows.reduce((s,x)=>s+x.amountPaise,0);
 // A rack takes products of its own metal only.
 let products=$derived(records.filter(x=>x.kind==='products'&&(r.kind!=='racks'||x.metal===r.metal)));
 let productOptions=$derived(products.map(p=>({value:p.id,label:`${p.name} · ${p.metal}`,hint:`${p.code} · ${p.stocks.map(stockChip).join(', ')||'no stock yet'}`,text:`${p.name} ${p.code} ${p.qrCode} ${p.category} ${p.metal}`,exact:[p.qrCode,p.code]})));
 let picked=$derived(products.find(p=>p.id===pickId));
 // The label encodes the record's QR code value, so any scanner or the search box finds it.
 // A product's Pending tag: what invoices and works still pending hold of it, asked again after each reload.
 $effect(()=>{if(r.kind!=='products'||!store)return;void store.refreshed;const m=r.metal;untrack(()=>store!.loadHolds(m).catch(()=>{/* the page shows without the tag */}))});
 let hold=$derived(r.kind==='products'?store?.holdOf(r):undefined);
 $effect(()=>{if(r.kind==='products'||r.kind==='racks')qr=qrUrl(r.qrCode||r.code)});
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit'}).format(new Date(at));
 // A Pending (draft) invoice is confirmed here: what its lines would take that is not there shows first (stockcheck.ts), to fill or to
 // edit the bill. Once shown, Confirm invoice sends it, and the API decides.
 let issueAsk=$state(false);
 let issueShort=$derived(r.kind==='invoices'&&r.status==='draft'?stockShortages(r.lines,records,r.type||'sales',imit):[]);
 function issue(){if(issueShort.length&&!issueAsk){issueAsk=true;return}void run('issue')}
 // Convert to invoice on an order goes step by step (OrderConvert); an estimate converts at once.
 let convertOpen=$state(false);
 async function run(name:Action,body?:unknown){error='';try{await action(name,body);stockOpen=false;archiveOpen=false;if(name==='shift')shiftOpen=false}catch(e){error=(e as Error).message}}
 // The delivery slip of an invoice or retail bill (Settings → Printing → Delivery slip), in this browser's print dialog.
 async function deliverySlip(){pdfBusy=true;error='';try{await withPDF(`delivery:${r.id}`,pdf=>pdf.printDeliverySlip(r,company,records))}catch(e){error=(e as Error).message}finally{pdfBusy=false}}
 async function downloadPDF(){pdfBusy=true;error='';try{await withPDF(`pdf:${r.id}`,pdf=>pdf.exportRecordPDF(r,company,records,metal))}catch(e){error=(e as Error).message}finally{pdfBusy=false}}
 // Documents print as their PDF, with the print settings (page size, copies, details, signature); customers and products print the page.
 // Print is always this browser's print dialog.
 async function printNow(){if(!printsPDF(r)){print();return}pdfBusy=true;error='';try{await withPDF(`print:${r.id}`,pdf=>pdf.printRecordPDF(r,company,records,metal))}catch(e){error=(e as Error).message}finally{pdfBusy=false}}
 // Instant Print: AnnexOne Desktop on the printing computer prints at once: the same PDF (a rack: its label), or a product's tag or
 // barcode (the two built-in labels, filled by the API from the product or one specific stock touch).
 let instantBusy=$state(false);
 let instant=$derived(printsPDF(r)||['customers','employees','racks'].includes(r.kind));
 let instantReason=$derived(instantOff(store.printingDevices));
 let instantReady=$derived(!instantReason);
 // A customer's or employee's statement asks its page in the Instant Print window first; closing it prints nothing.
 async function instantNow(label:'qr'|'barcode'='qr',stock?:Stock){
  const options=(r.kind==='customers'||r.kind==='employees')?await askPrintOptions(company,`Statement · ${r.name}`,r.kind==='employees'?'employee':'statement'):undefined;
  if(options===null)return;
  instantBusy=true;error='';
  // A customer's page holds their latest bills only; the statement asks for all of them.
  try{toast.success(r.kind==='products'?await instantProduct(company,r,label,stock):await (await import('$lib/pdf')).instantPrintRecord(r,company,r.kind==='customers'?(await store.papers(r,metal)).records:records,metal,getLabelSize('rack'),options))}
  catch(e){toast.error((e as Error).message||'Could not send it to the printer')}finally{instantBusy=false}}
 onMount(()=>{
  const onGlobalInstant=(e:Event)=>{
   if(e.defaultPrevented)return;
   if(document.querySelector('[role="dialog"]'))return;
   if(r.kind!=='products'&&!instant)return;
   e.preventDefault();
   if(!instantReady){toast.error(`Instant Print is off: ${instantReason}`);return}
   if(!instantBusy&&!pdfBusy)void instantNow();
  };
  const onGlobalPrint=(e:Event)=>{if(e.defaultPrevented||document.querySelector('[role="dialog"]'))return;e.preventDefault();if(!pdfBusy)void printNow()};
  window.addEventListener('annex:instant-print',onGlobalInstant);
  window.addEventListener('annex:print',onGlobalPrint);
  return ()=>{window.removeEventListener('annex:instant-print',onGlobalInstant);window.removeEventListener('annex:print',onGlobalPrint)};
 });
 async function rackPDF(){pdfBusy=true;error='';try{await withPDF(`pdf:${r.id}`,pdf=>pdf.exportRackSheetsPDF([r],records,getLabelSize('rack')))}catch(e){error=(e as Error).message}finally{pdfBusy=false}}
 async function addComment(e:SubmitEvent){e.preventDefault();error='';try{await comment(r,commentText);commentText=''}catch(err){error=(err as Error).message}}
 // Adjust stock: Add or Remove, and a typed minus picks Remove (phones whose number keypad has no minus use the switch). The weight
 // and pieces count without their sign; the switch gives it. What the touch holds now and after shows as it is typed.
 let adjOut=$state(false);let adjTouch=$state<number|undefined>();let adjWeight=$state<number|undefined>();let adjPieces=$state<number|undefined>();
 $effect(()=>{if(stockOpen&&r.kind==='products'&&!imit&&adjTouch===undefined&&r.stocks.length)untrack(()=>{adjTouch=r.stocks[0].touchBps/100})});
 let adjScaleWeight=$derived.by(()=>{const mg=scale.deductedWeightMg();return mg===null?null:Number((mg/1000).toFixed(3))});
 $effect(()=>{if(!stockOpen||r.kind!=='products'||!hasFeature('printing'))return;return scale.acquire()});
 function applyAdjustScale(){const res=scale.readF9();if(res.error){toast.error(res.error);return}
  if(res.field==='pieces'){if(!imit||res.pieces===undefined){toast.error('Only piece-counted metals take pieces in stock');return}adjPieces=res.pieces;toast.success(`Loaded ${res.pieces} pcs from scale`,{duration:1500});return}
  if(res.weightMg!==undefined){adjWeight=toUnit(res.weightMg,wUnit);if(imit&&res.pieces&&res.pieces>0)adjPieces=res.pieces;toast.success(`Scale weight ${adjWeight} ${wUnit} loaded`,{duration:1500})}}
 function adjustKey(e:KeyboardEvent){if(stockOpen&&r.kind==='products'&&hasFeature('printing')&&e.key==='F9'){e.preventDefault();applyAdjustScale()}}
 const signed=(v:number|undefined,by:number)=>(adjOut?-1:1)*Math.round(Math.abs(v||0)*by);
 let adjDelta=$derived(signed(adjWeight,mgPer(wUnit)));let adjPcs=$derived(imit?signed(adjPieces,1):0);let adjTouchBps=$derived(imit?0:Math.round((adjTouch||0)*100));
 let adjHeld=$derived(r.kind==='products'?r.stocks.find(s=>s.touchBps===adjTouchBps):undefined);
 let adjAfter=$derived({mg:(adjHeld?.weightMg??0)+adjDelta,pcs:(adjHeld?.pieces??0)+adjPcs});
 let adjShort=$derived(adjAfter.mg<0||adjAfter.pcs<0);
 // Stock removed comes off the racks too: off the rack picked (at first the one holding most of that touch), then, past what it holds,
 // off stock on no rack, then off the other racks, the heaviest first. A touch removed whole leaves every rack. The server does the same
 // (ledger.rs take_off_racks); adjMoves shows it before it is saved.
 let adjFrom=$state<string|undefined>();
 let adjLines=$derived(racks.filter(x=>x.touchBps===adjTouchBps).sort((a,b)=>b.weightMg-a.weightMg||(b.pieces??0)-(a.pieces??0)));
 // Gold and silver stock is weight alone: a rack that counts only pieces has none of it to give until the touch is gone.
 let adjRacks=$derived(adjLines.filter(x=>x.weightMg>0||imit&&(x.pieces??0)>0));
 let adjLoose=$derived({mg:Math.max(0,(adjHeld?.weightMg??0)-adjLines.reduce((t,x)=>t+x.weightMg,0)),pcs:imit?Math.max(0,(adjHeld?.pieces??0)-piecesOf(adjLines)):0});
 let adjRack=$derived(!mayRack?'':adjFrom!==undefined&&(adjFrom?adjRacks.some(x=>x.rack.id===adjFrom):adjLoose.mg+adjLoose.pcs>0)?adjFrom:adjRacks[0]?.rack.id??'');
 let adjMoves=$derived.by(()=>{
  if(!adjOut||adjShort||!(adjDelta||adjPcs))return [];
  const all=!adjAfter.mg&&!adjAfter.pcs;let mg=Math.max(0,-adjDelta),pcs=Math.max(0,-adjPcs);
  const off=(x:typeof adjLines[number])=>{const held=x.pieces??0,w=all?x.weightMg:Math.min(mg,x.weightMg),p=all?held:Math.min(pcs,held);mg=Math.max(0,mg-w);pcs=Math.max(0,pcs-p);
   const gone=w===x.weightMg&&(p===held||!imit&&w>0);return {id:x.rack.id,name:x.rack.name,was:qtyLabel(x.weightMg,held),now:gone?'':qtyLabel(x.weightMg-w,held-p),moved:w+p>0}};
  const first=adjLines.filter(x=>x.rack.id===adjRack).map(off);
  mg-=Math.min(mg,adjLoose.mg);pcs-=Math.min(pcs,adjLoose.pcs);
  return [...first,...adjLines.filter(x=>x.rack.id!==adjRack).map(off)].filter(x=>x.moved);
 });
 const minusPicksRemove=(e:Event)=>{if((e.currentTarget as HTMLInputElement).valueAsNumber<0)adjOut=true};
 let adjAt=$derived(imit?'':` at ${percent(adjTouchBps)}`);
 // The range groups this touch goes to: those of the product whose range holds it.
 // An order's slip for the party (pdf.ts buildOrderSlipPDF): printed here, or downloaded.
 async function slipNow(download:boolean){try{await withPDF(`${download?'slip-pdf':'slip'}:${r.id}`,pdf=>(download?pdf.exportOrderSlipPDF:pdf.printOrderSlip)(r,company,records))}catch(e){toast.error((e as Error).message)}}
 let adjRanges=$derived(r.kind==='products'&&adjTouchBps?ownRanges.filter(v=>!v.range||inRange(v.range,adjTouchBps)).map(v=>v.path):[]);
 async function adjust(e:SubmitEvent){e.preventDefault();error='';const reason=String(new FormData(e.currentTarget as HTMLFormElement).get('reason')??'');
  if(!adjDelta&&!adjPcs){error=`Enter ${imit?'a weight or pieces':'a weight'} to ${adjOut?'remove':'add'}.`;return}
  if(adjShort){error=`Only ${qtyLabel(adjHeld?.weightMg??0,adjHeld?.pieces??0)} in stock${adjAt}: that is less than what comes off.`;return}
  await run('stock',{delta:adjDelta,pieces:adjPcs,touchBps:adjTouchBps,reason,rackId:adjOut?adjRack:''});if(!error){adjWeight=undefined;adjPieces=undefined;adjFrom=undefined;adjOut=false}}
 // A picked product goes on to its touch, selected so typing replaces it; Enter there goes on to the weight.
 const focusInput=(id:string)=>{const el=document.getElementById(id);if(el instanceof HTMLInputElement){el.focus();el.select()}};
 function pickProduct(){scanDone='';scanTouch=picked?.stocks[0]?picked.stocks[0].touchBps/100:undefined;scanWeight=undefined;scanPieces=undefined;if(picked)setTimeout(()=>focusInput(!imit?'rack-touch':holds.weight?'rack-weight':'rack-pieces'))}
 function touchKey(e:KeyboardEvent){if(e.key!=='Enter')return;e.preventDefault();focusInput(holds.weight?'rack-weight':'rack-pieces')}
 // A product scanned with this device's camera or a paired phone.
 function scanned(s:Scan){if(!s.productId)return;error='';if(pickId&&pickId!==s.productId){scanQueue.push(s.productId);return}pickId=s.productId;pickProduct()}
 async function addToRack(e:SubmitEvent){e.preventDefault();if(!picked){error='Choose a product: search by name or scan its barcode.';return}const touchBps=imit?0:Math.round((scanTouch||0)*100),weightMg=holds.weight?fromUnit(scanWeight,wUnit):0,pieces=holds.pieces?Math.round(scanPieces||0):0;
  if(!imit&&(touchBps<1||touchBps>10000)){error='Enter a purity of 0.01–100%.';return}
  if(weightMg<0||pieces<0||weightMg+pieces<1||(holds.weight&&!holds.pieces&&weightMg<1)||(holds.pieces&&!holds.weight&&pieces<1)){error=`Enter ${holds.weight&&holds.pieces?'a weight or pieces':holds.weight?'a weight':'a number of pieces'} above zero.`;return}
  const name=picked.name;await run('stock',{productId:picked.id,touchBps,weightMg,pieces,keepStock:placeOnly});if(!error){scanDone=`${placeOnly?'Placed':'Added'} ${qtyLabel(weightMg,pieces)} of ${name}. Add the next product.`;pickId='';scanTouch=undefined;scanWeight=undefined;scanPieces=undefined;const next=scanQueue.shift();if(next){pickId=next;pickProduct()}}}
 async function shift(e:SubmitEvent){e.preventDefault();const weightMg=holds.weight?fromUnit(shiftWeight,wUnit):0,pieces=holds.pieces?Math.round(shiftPieces||0):0;
  if(!shiftItem||!shiftTo||weightMg<0||pieces<0||weightMg+pieces<1||weightMg>shiftItem.weightMg||pieces>(shiftItem.pieces??0)){error=`Choose a line, a rack to shift to, and up to ${shiftItem?qtyLabel(shiftItem.weightMg,shiftItem.pieces):'its weight'}.`;return}
  await run('shift',{toRackId:shiftTo,productId:shiftItem.productId,touchBps:shiftItem.touchBps,weightMg,pieces});if(!error){shiftLine=0;shiftWeight=r.rackItems[0]?toUnit(r.rackItems[0].weightMg,wUnit):undefined;shiftPieces=r.rackItems[0]?.pieces||undefined;shiftTo=''}}
 const next:Record<string,string>={open:'in_progress',in_progress:'ready',ready:'completed'};
</script>
{#snippet stat(label:string,value:string,sub?:string,dot?:string)}<div class="rounded-lg border p-4"><div class="label flex items-center gap-1.5">{#if dot}<span class={['metal-dot',dot.toLowerCase()]}></span>{/if}{label}</div><div {@attach fit} class="mt-1 text-xl font-semibold tabular-nums break-words">{value}</div>{#if sub}<div class="label mt-1">{sub}</div>{/if}</div>{/snippet}
{#snippet balanceFacts()}{const b=$derived(r.balance!)}<section class="grid gap-3"><h3 class="font-medium">{r.direction==='paid'||r.type.startsWith('purchase')?'Supplier':'Customer'} balance{party?` · ${party.name}`:''}</h3>
 <BalanceChange wide fine={!imit} entry={r.kind==='payments'?'This payment':'This bill'} metal={r.metal} beforePaise={b.beforePaise} afterPaise={b.afterPaise} beforeFineMg={b.beforeFineMg} afterFineMg={b.afterFineMg} at={b.at}/>
 {#if !imit&&r.customerId}<FineActivity kind={r.kind} id={r.id} metal={r.metal} fallbackFineMg={party?fineOf(party,r.metal):b.afterFineMg} docFineAt={b.at??''} refreshKey={r.rev??''}/>{/if}</section>{/snippet}
{#snippet partyTabs(tabs:string[][])}<Tabs.List {@attach slideMark} class="mark-list no-print no-scrollbar relative flex gap-1 overflow-x-auto overflow-y-hidden" aria-label={`${r.name}: open and settled data`}>
 {#each tabs as [value,label] (value)}<Tabs.Trigger {value} class="shrink-0 rounded-md px-3 py-1.5 text-sm font-medium text-muted-foreground transition-colors hover:text-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
</Tabs.List>{/snippet}
{#snippet settledTab()}<Tabs.Content value="settled">{#if partyView==='settled'}{#key r.rev}<Settlements {store} type={r.kind==='employees'?'employees':'customers'} party={r} writable={settleable}/>{/key}{/if}</Tabs.Content>{/snippet}
<svelte:window onkeydown={adjustKey}/>
<div class="grid gap-5">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div class="min-w-0"><div class="label flex items-center gap-1.5">{#if r.metal}<span class={['metal-dot',r.metal.toLowerCase()]}></span><span>{r.metal}</span><span aria-hidden="true">·</span>{/if}{r.kind==='retail'?`Retail invoice · ${taxLabel(r)}`:r.kind==='invoices'?`${invoiceTypes[r.type]||'Sales'} invoice · ${taxLabel(r)}`:r.kind==='estimates'?`${invoiceTypes[r.type]||'Sales'} estimate · ${taxLabel(r)}`:r.kind==='payments'?`Payment ${r.direction==='paid'?'paid':'received'}`:r.kind==='orders'&&r.type==='purchase'?`Purchase order${r.aesTo?` · sent to ${r.aesName||'the supplier'} on AES`:''}`:r.kind==='commodities'?`Metal stock · ${r.direction==='check'?'stock check':r.direction==='out'?'removed':'added'}`:kindLabels[r.kind].one}</div><h2 class="text-2xl font-semibold break-words">{r.kind==='retail'?r.code:r.name||r.code}</h2><div class="label">{r.kind==='retail'?r.name:r.name?r.code:r.customerName}{r.date&&!['customers','products','racks','employees'].includes(r.kind)?` · ${dateLabel(r.date)}`:''}</div></div>
  <div class="flex items-center gap-3">{#if r.kind==='commodities'}<Status value={r.direction}/>{:else}<Status value={r.kind==='products'?(isLow(r)?'low':'ok'):r.kind==='customers'?limitNow:isLowRack(r,settings)?'low':settled?billStatus(settled.status):r.status}/>{/if}<span class="hidden text-right text-xs print:block">{company.name}<br/>{[company.address,company.city].filter(Boolean).join(', ')}{company.gstin?` · GSTIN ${company.gstin}`:''}</span></div>
 </div>

 {#if r.kind==='customers'}
  <!-- Who they are and how to reach them, then where they stand in the working metal, then their limits. -->
  <div class="grid gap-4 rounded-xl border bg-gradient-to-br from-muted/60 to-transparent p-4 sm:p-5">
   <div class="flex flex-wrap items-start gap-4">
    <span class="grid size-14 shrink-0 place-items-center rounded-full bg-black text-lg font-semibold text-white" aria-hidden="true">{initials(r.name)}</span>
    <div class="grid min-w-0 flex-1 gap-1">
     <div class="flex flex-wrap items-center gap-2"><span class="text-lg font-semibold break-words">{r.businessName||r.name}</span>{#if r.username}<span class="inline-flex items-center gap-1 rounded-full bg-primary/10 px-2 py-0.5 text-xs font-medium text-primary"><Network class="size-3"/>@{r.username}</span>{/if}{#if r.aesOk}<span class="inline-flex items-center gap-1 rounded-full bg-emerald-500/10 px-2 py-0.5 text-xs font-medium text-emerald-700"><BadgeCheck class="size-3"/>On AnnexOne</span>{/if}</div>
     <p class="label">{partyTypeLabels[partyTypeOf(r)]} · {r.businessName?`${r.name} · `:''}{r.code}{r.gstin?` · GSTIN ${r.gstin}`:''}{r.state?` · ${r.state}`:''}</p>
     <div class="flex flex-wrap gap-2 pt-1">
      {#each r.phones as phone,i (i)}<a class="inline-flex items-center gap-1.5 rounded-md border bg-background px-2.5 py-1 text-sm hover:bg-muted" href={`tel:${phone.replace(/[^\d+]/g,'')}`}><Phone class="size-3.5"/>{phone}</a>{:else}<span class="text-destructive inline-flex items-center gap-1.5 rounded-md border border-destructive/40 px-2.5 py-1 text-sm font-medium"><Phone class="size-3.5"/>No phone: edit to add one</span>{/each}
      {#if r.email}<a class="inline-flex items-center gap-1.5 rounded-md border bg-background px-2.5 py-1 text-sm hover:bg-muted" href={`mailto:${r.email}`}><Mail class="size-3.5"/>{r.email}</a>{/if}
      {#if r.address||r.city||r.state}<span class="inline-flex items-center gap-1.5 rounded-md border bg-background px-2.5 py-1 text-sm"><MapPin class="size-3.5"/>{[r.address,r.city,r.state].filter(Boolean).join(', ')}</span>{/if}
     </div>
    </div>
   </div>
   <div class="grid gap-3 sm:grid-cols-3">
    <div class="rounded-lg border bg-background p-4"><div class="label flex items-center gap-1.5"><span class={['metal-dot',metal.toLowerCase()]}></span>Amount · {metal.toLowerCase()}</div><Owed class="mt-1 justify-items-start" amount="text-2xl" value={balance} format={money}/><div class="label mt-1">Opening {money(amountOf(r,metal,true))}</div></div>
    {#if !imit}<div class="rounded-lg border bg-background p-4"><div class="label flex items-center gap-1.5"><span class={['metal-dot',metal.toLowerCase()]}></span>Fine · {metal.toLowerCase()}</div><Owed class="mt-1 justify-items-start" amount="text-2xl" value={fineNow} format={grams}/><div class="label mt-1">Opening {grams(fineOf(r,metal,true))}</div></div>{/if}
    <div class="grid content-start gap-2 rounded-lg border bg-background p-4"><div class="label">Credit score · {metal.toLowerCase()}</div>{#if credit}<CreditScore score={credit}/>{:else}<Skeleton class="h-36 w-full"/>{/if}<p class="label text-xs">Average days from a sales bill to its last rupee and gram paid. Green 30 days or less, black up to 60, red more.</p></div>
   </div>
  </div>

  <!-- Dues in the working metal: what is owed (bills less payments, as the balance holds it), its last bill and payment (the days count
       from the last payment; with none yet, the first bill), and the
       bills still open as the payments settle them (lib/algorithms.ts); red when Settings → Notifications → Customer dues would notify. -->
  {#if dues&&(dues.owedPaise>0||dues.owedFineMg>0)}<section class={['grid gap-2 rounded-xl border p-4 sm:p-5',dues.alert.on?'border-red-300 bg-red-50/60':'']} aria-label="Dues">
   <div class="flex flex-wrap items-baseline justify-between gap-2"><h3 class="font-semibold">Dues · {metal.toLowerCase()}</h3><span class={['text-sm',dues.alert.on?'font-semibold text-red-700':'label']}>{dues.alert.on?`No payment for ${dues.alert.days} days`:dues.lastPayment?`Last payment ${dues.since} day${dues.since===1?'':'s'} ago`:dues.firstBill?`No payment since the first bill, ${dues.since} day${dues.since===1?'':'s'} ago`:''}</span></div>
   <dl class="facts"><div><dt>Owes</dt><dd class="tabular-nums">{[dues.owedPaise>0?money(dues.owedPaise):'',dues.owedFineMg>0&&!imit?`${grams(dues.owedFineMg)} fine`:''].filter(Boolean).join(' · ')}</dd></div><div><dt>Last bill</dt><dd>{dues.lastBill?dateLabel(dues.lastBill):'—'}</dd></div><div><dt>Last payment</dt><dd>{dues.lastPayment?dateLabel(dues.lastPayment):'None yet'}</dd></div><div><dt>Bills still open</dt><dd>{dues.open}{dues.oldest?` · oldest ${dateLabel(dues.oldest)}`:''}</dd></div></dl>
   {#if settings.dueAlert}<p class="label">Settings notify past {settings.dueDays} days{settings.dueMinPaise?`, owing ${money(settings.dueMinPaise)} or more`:''}{settings.dueMinFineMg?` and ${grams(settings.dueMinFineMg)} fine or more`:''}.</p>{:else}<p class="label">Turn on Customer dues under <a class="underline underline-offset-2" href="/settings?tab=notifications">Settings → Notifications</a> to be notified of customers like this.</p>{/if}
  </section>{/if}
  <!-- Orders still open for this customer (not completed, cancelled or fully invoiced), so a visit or call starts from what they wait for. -->
  {#if openOrders.length}<section class="grid gap-2 rounded-xl border p-4 sm:p-5" aria-label="Incomplete orders">
   <div class="flex flex-wrap items-baseline justify-between gap-2"><h3 class="flex items-center gap-2 font-semibold"><FileStack class="size-4"/>Incomplete orders ({openOrders.length})</h3><a class="label text-sm hover:underline" href="/orders?progress=unfinished">All unfinished orders</a></div>
   <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Order</th><th>Date</th><th>Due</th><th>Metal</th><th class="num">Items</th><th class="num">Weight</th><th class="num">Fine</th><th>Status</th></tr></thead><tbody>
    {#each openOrders as o (o.id)}<tr><td><a class="font-medium hover:underline" href={`/orders/${o.id}`}>{o.code}</a>{#if o.invoiceIds?.length}<Badge variant="secondary" class="ml-2">Part invoiced</Badge>{/if}</td><td class="whitespace-nowrap">{dateLabel(o.date)}</td><td class={['whitespace-nowrap',o.dueDate&&o.dueDate<today()?'font-semibold text-red-700':'']}>{o.dueDate?dateLabel(o.dueDate):'—'}</td><td>{o.metal||'—'}</td><td class="num">{o.lines.length}</td><td class="num tabular-nums">{grams(o.lines.reduce((t,l)=>t+(l.netWeightMg||l.weightMg),0))}</td><td class="num tabular-nums">{grams(o.lines.reduce((t,l)=>t+l.fineMg,0))}</td><td><Status value={o.status}/></td></tr>{/each}
   </tbody></Table.Root></div>
  </section>{/if}
  <!-- Only the limits of the party's type: credit for a customer, debit for a vendor, the two for both. They are set right here. -->
  <section class="grid gap-3 rounded-xl border p-4 sm:p-5">
   <div class="flex flex-wrap items-center justify-between gap-2"><h3 class="flex items-center gap-2 font-semibold"><ShieldCheck class="size-4"/>{limitsTitle(r)}</h3>
    <div class="flex items-center gap-2">{#if limitsNow.length}<span class={['rounded-full px-2.5 py-0.5 text-xs font-semibold',limitNow==='over'?'bg-red-600 text-white':limitNow==='near'?'bg-amber-500/15 text-amber-800':'bg-emerald-600/10 text-emerald-700']}>{limitNow==='over'?'Over the limit':limitNow==='near'?'Near the limit':'Within limits'}</span>{/if}
     {#if writable&&store&&!r.part}<Button variant="outline" size="sm" class="no-print" onclick={()=>limitsOpen=true}>{limitsNow.length?'Change':'Set a limit'}</Button>{/if}</div></div>
   {#if limitsNow.length}<LimitBars uses={limitsNow} wide/>
   {:else}<p class="label">{plays(r,'customer')&&plays(r,'vendor')?'No limit yet: set the most they may owe you, and the most you may owe them.':plays(r,'vendor')?'No limit yet: set the most you may owe them.':'No limit yet: set the most they may owe you.'}</p>{/if}
   <p class="label text-xs">Bills and payments show the room left and warn when little of it remains; they can still be saved.</p>
  </section>
  {#if r.notes}<section class="grid gap-1 rounded-xl border p-4 sm:p-5"><h3 class="flex items-center gap-2 font-semibold"><StickyNote class="size-4"/>Business details</h3><p class="whitespace-pre-wrap">{r.notes}</p></section>{/if}
  <Tabs.Root bind:value={partyView} class="grid gap-3">
   {@render partyTabs([['open',`Latest ${metal.toLowerCase()} bills, payments and process works`],['processes',`Processes (${customerSteps.length})`],['settled','Settled data']])}
   <Tabs.Content value="open"><div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Reference</th><th>Date</th><th>Detail</th><th class="num">Amount</th><th>Status</th></tr></thead><tbody>
    {#each activity as x (x.id)}<tr><td><a class="font-medium hover:underline" href={`/${kindPath(x.kind)}/${x.id}`}>{x.code}</a></td><td class="whitespace-nowrap">{dateLabel(x.date)}</td><td>{x.kind==='works'?`Process work · ${x.name||workLabel(x,company)}`:x.kind==='invoices'?`${invoiceTypes[x.type]||'Sales'} · ${taxLabel(x)}`:`${x.direction==='paid'?'Paid':'Received'} · ${paymentParts(x).map(p=>p.label).join(' + ')}`}</td><td class="num">{x.kind==='works'?money(x.processCustomerAmountPaise??0):x.kind==='invoices'?money(x.amountPaise):paymentParts(x).map(p=>p.short).join(' + ')}</td><td>{#if x.kind==='works'}<span class="label">On their account</span>{:else}<Status value={x.status}/>{/if}</td></tr>{:else}<tr><td colspan="5" class="label">{page?`No issued ${metal.toLowerCase()} bills, payments or process works yet.`:'Loading…'}</td></tr>{/each}
   </tbody></Table.Root></div></Tabs.Content>
   <Tabs.Content value="processes"><ProcessJobs {store} rows={customerSteps} writable={canWrite(store.user?.role??'','products')} customer={r.id}/></Tabs.Content>
   {@render settledTab()}
  </Tabs.Root>
 {:else if r.kind==='employees'}
  {const showWeight=$derived(!imit&&(!!fineOf(r,metal)||!!fineOf(r,metal,true)||works.some(w=>w.type==='diff')||wages.some(w=>!!w.fineMg)||(r.templateIds?.length?r.templateIds.some(id=>company.workTemplates?.find(t=>t.id===id)?.type==='diff'):(company.workTemplates??[]).some(t=>t.type==='diff'))))}
  <div class={['grid gap-3',showWeight?'sm:grid-cols-4':'sm:grid-cols-3']}>
   {@render stat('Balance',owed(r.closingPaise,money),`Opening ${owed(r.openingPaise,money)}`)}
   {#if showWeight}{@render stat(`Weight (${metal.toLowerCase()})`,owed(fineOf(r,metal),grams),`Opening ${owed(fineOf(r,metal,true),grams)}`)}{/if}
   {@render stat('Work',paysIn?money(sum(works)):'…',paysIn?`${works.length} since the last settlement`:'Loading…')}
   {@render stat('Paid',paysIn?money(sum(wages)):'…',paysIn?`${wages.length} since the last settlement`:'Loading…')}
  </div>
  <dl class="facts">{#if isSelfEmployee(r)}<div><dt>Type</dt><dd>Company (default employee)</dd></div>{/if}<div><dt>Phone numbers</dt><dd>{r.phones.join(', ')||'—'}</dd></div><div><dt>Address</dt><dd>{r.address||'—'}</dd></div>
   {#if isAffiliate(r)}<div><dt>Affiliate partner</dt><dd>{r.affInvoiceBps?`${percent(r.affInvoiceBps)} on invoices`:'No invoice commission'}</dd></div>
    <div class="sm:col-span-2"><dt>Commission on works</dt><dd>{(r.affWorks??[]).map(x=>`${company.workTemplates?.find(t=>t.id===x.templateId)?.name??'A removed template'}: ${affRuleLabel(x)}`).join(' · ')||'None'}</dd></div>
   {:else}{const est=$derived(r.employeeCosts?.find(e=>e.primary)??r.employeeCosts?.[0])}{const t=$derived(est?employeeCostTotals(est):null)}
    <div class="sm:col-span-2"><dt>Cost estimate</dt><dd>{#if est&&t}{est.name}: costs {money(t.monthPaise)} a month · {money(t.dayPaise)} a day · {money(t.hourPaise)} an hour{#each est.outputs.slice(0,3) as o,i (o.id)}{#if t.outputs[i].unitCost} · {o.name||'work'} {money(t.outputs[i].unitCost)} / {outputUnits[o.unit]}{/if}{/each}{#if (r.employeeCosts?.length??0)>1}<span class="label"> · {r.employeeCosts?.length} versions</span>{/if}{:else}None yet{/if} <Button size="sm" variant="outline" class="no-print ml-1" href={`/marginer?employee=${r.id}`}>Open cost estimator</Button></dd></div>{/if}</dl>
  <Tabs.Root bind:value={partyView} class="grid gap-3">
   {@render partyTabs([['open',`Works${isAffiliate(r)?' and commissions':''} (${works.length})`],['paid',`Work payments (${wages.length})`],['processes',`Processes (${employeeSteps.length})`],['settled','Settled data']])}
   <Tabs.Content value="open"><WorkTable rows={works}/></Tabs.Content>
   <Tabs.Content value="processes"><ProcessJobs {store} rows={employeeSteps} writable={canWrite(store.user?.role??'','products')}/></Tabs.Content>
   <Tabs.Content value="paid"><div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Reference</th><th>Date</th><th>Method</th>{#if showWeight}<th class="num">Weight</th>{/if}<th class="num">Amount</th></tr></thead><tbody>
    {#each wages as x (x.id)}<tr><td><a class="font-medium hover:underline" href={`/wages/${x.id}`}>{x.code}</a></td><td class="whitespace-nowrap">{dateLabel(x.date)}</td><td>{x.method}{#if x.cutPaise}<div class="label">{wageNote(x,grams,money,rateSaid)}</div>{/if}</td>{#if showWeight}<td class="num">{x.fineMg?grams(x.fineMg):'—'}</td>{/if}<td class="num">{money(x.amountPaise)}</td></tr>{:else}<tr><td colspan={showWeight?5:4} class="label">No payments since the last settlement.</td></tr>{/each}
   </tbody></Table.Root></div></Tabs.Content>
   {@render settledTab()}
  </Tabs.Root>
 {:else if r.kind==='works'}
  {const step=$derived(workProduct?.processes?.find(p=>p.id===r.processId))}
  {#if isCommission(r)}{const src=$derived(records.find(x=>x.id===r.affiliateSource))}
  <dl class="facts"><div><dt>Affiliate partner</dt><dd><a class="hover:underline" href={`/employees/${r.customerId}`}>{r.customerName}</a></dd></div><div><dt>Commission on</dt><dd>{#if src}<a class="hover:underline" href={`/${kindPath(src.kind)}/${src.id}`}>{src.code}</a>{:else}A bill or work no longer listed (deleted or settled){/if}</dd></div>
   <div><dt>Amount</dt><dd>{money(r.amountPaise)}{r.affiliateBps?` · ${percent(r.affiliateBps)}`:''}{r.amountPaise<0?' (taken back)':''}</dd></div><div><dt>Date</dt><dd>{dateLabel(r.date)}</dd></div>
   {#if r.balance}<div><dt>Partner balance after</dt><dd>{owed(r.balance.afterPaise,money)}</dd></div>{/if}</dl>
  <p class="label">The commission follows its bill or work: change or delete that, and this entry follows. It is paid and settled with the partner's works.</p>
  {:else}
  <dl class="facts"><div><dt>Employee</dt><dd><a class="hover:underline" href={`/employees/${r.customerId}`}>{r.customerName}</a></dd></div><div><dt>Template</dt><dd>{workLabel(r,company)}</dd></div><div><dt>Work type</dt><dd>{workTypeOf(r)?.label||r.type}</dd></div>
   {#each workTypeOf(r)?.fields??[] as f (f.key)}<div class={f.type==='pieces'||f.type==='items'||f.type==='comment'?'sm:col-span-2':''}><dt>{f.label}</dt><dd>{workCell(r,f,workShown)||'—'}</dd></div>{/each}
   <div><dt>State</dt><dd>{#if r.status==='draft'}<span class="font-medium text-blue-700">Pending</span>: nothing is posted for it yet; finish it to count its amount, stock and process{:else if r.open}<span class="font-medium text-amber-800">Unfinished</span>: given out on {dateLabel(r.date)}, not back yet{:else}Finished{r.doneDate?` · came back on ${dateLabel(r.doneDate)}`:''}{/if}</dd></div>
   {#if r.merged?.length}<div class="sm:col-span-2"><dt>Merged from {r.merged.length} works</dt><dd><ul class="grid gap-0.5 tabular-nums">{#each r.merged as m (m.id)}<li><span translate="no">{m.code}</span> <span class="label">· {[dateLabel(m.date),m.netMg?`${grams(m.netMg)} net`:m.weightMg?`${grams(m.weightMg)} given`:'',m.pieces?`${m.pieces.toLocaleString('en-IN')} pcs`:'',money(m.amountPaise)].filter(Boolean).join(' · ')}</span></li>{/each}</ul></dd></div>{/if}
   {#if r.workItems?.some(p=>!p.productId)}<div class="sm:col-span-2"><dt>Products typed by name</dt><dd>{r.workItems.filter(p=>!p.productId).map(p=>p.name).join(', ')}: not in your products, so stock never moves for them.</dd></div>{/if}
   {#if r.removeStock&&r.status==='draft'}<div class="sm:col-span-2"><dt>Product stock</dt><dd>The picked products’ weight comes off stock when this work is finished.</dd></div>
   {:else if r.removeStock}<div class="sm:col-span-2"><dt>Product stock</dt><dd>{!r.stockFull&&r.workItems?.some(p=>p.productId&&p.hasReturn)?'Products with a return weight keep that weight as the returned balance and remove only the difference from stock; products without a return weight remove their full given weight.':'The picked products’ weight was taken off stock.'} Editing this work moves stock by the change; deleting it puts the weight back.</dd></div>{/if}
   {#if r.processId}<div class="sm:col-span-2"><dt>Product process</dt><dd>{#if workProduct&&step}<a class="hover:underline" href={`/products/${workProduct.id}`}>{step.code} · {step.name} · {workProduct.name}</a> · {processStatuses[step.status]}{step.workId===r.id?' (finished by this work)':''} · <a class="hover:underline" href={processHref(workProduct.id,step.customerId)}>Open the process</a>{:else}A process no longer on its product{/if}</dd></div>{/if}
   {#if r.processCustomerId&&r.processCustomerAmountPaise}{const payer=$derived(records.find(x=>x.kind==='customers'&&x.id===r.processCustomerId))}<div class="sm:col-span-2"><dt>Charged to customer</dt><dd class="tabular-nums">{money(r.processCustomerAmountPaise)} on the account of {#if payer}<a class="hover:underline" href={`/customers/${payer.id}`}>{payer.name}</a>{:else}the process's customer{/if}{r.processChargeSettled?' · settled with them':''}</dd></div>{/if}
   {#if r.processOwn&&r.processId}<div class="sm:col-span-2"><dt>Customer's prices on this work</dt><dd class="tabular-nums">{ownText(r)} = {money(ownPaise(r))}</dd></div>{/if}
   {#if workEarned&&!workEarned.self}<div class="sm:col-span-2"><dt>Profit on this work</dt><dd class="tabular-nums">The customer pays {money(workEarned.billedPaise)} · the work comes to {money(r.amountPaise)} · <span class={['font-semibold',workEarned.profitPaise<0?'text-red-700':'text-emerald-700']}>{money(workEarned.profitPaise)}</span></dd></div>{/if}
   {#if r.affiliateId}{const p=$derived(records.find(x=>x.id===r.affiliateId))}<div><dt>Affiliate partner</dt><dd>{#if p}<a class="hover:underline" href={`/employees/${p.id}`}>{p.name}</a>{:else}A removed partner{/if} · {money(r.affiliatePaise??0)}{r.affiliateBps?` (${percent(r.affiliateBps)})`:''}</dd></div>{/if}
   {#if r.balance}<div><dt>Employee balance after</dt><dd>{owed(r.balance.afterPaise,money)}{#if r.type==='diff'&&!imit} · {owed(r.balance.afterFineMg,grams)}{/if}</dd></div>{/if}</dl>{/if}
 {:else if r.kind==='wages'}
  <dl class="facts"><div><dt>Paid to</dt><dd><a class="hover:underline" href={`/employees/${r.customerId}`}>{r.customerName}</a></dd></div><div><dt>Amount</dt><dd>{money(r.amountPaise)}{#if r.cutPaise&&r.amountPaise!==r.cutPaise}<div class="label">{money(r.amountPaise-r.cutPaise)} money and {money(r.cutPaise)} in weight</div>{/if}</dd></div>{#if wageWeight(r)}<div><dt>Weight</dt><dd>{wageNote(r,grams,money,rateSaid)}{#if r.fineMg}<div class="label">Off the weight balance</div>{/if}</dd></div>{/if}<div><dt>Method</dt><dd>{r.method}</dd></div>
   {#if r.balance}<div><dt>Employee balance after</dt><dd>{owed(r.balance.afterPaise,money)}{#if r.fineMg&&!imit} · {owed(r.balance.afterFineMg,grams)}{/if}</dd></div>{/if}</dl>
 {:else if r.kind==='products'}
 {#if r.images.length||writable}<div class="no-print flex flex-wrap items-center gap-2 overflow-x-auto pb-1">
   {#each r.images as image,i (image)}
    <div class="group relative shrink-0">
     <button type="button" class="block cursor-zoom-in rounded" aria-label={`See ${r.name} image ${i+1} full size`} onclick={()=>viewImages(r.images,i,r.name)}>
      <img loading="lazy" decoding="async" src={imageSrc(image)} alt={`${r.name} image ${i+1}`} class="h-32 rounded border object-cover"/>
     </button>
     {#if writable}<button type="button" class="absolute top-1 right-1 hidden size-6 place-items-center rounded-full bg-black/70 text-white group-hover:grid" aria-label={`Remove image ${i+1}`} onclick={()=>void removeProductImage(i)}><X class="size-3.5"/></button>{/if}
    </div>
   {/each}
   {#if writable&&r.images.length<8}
    <label class="flex h-32 w-28 shrink-0 cursor-pointer flex-col items-center justify-center gap-1.5 rounded border border-dashed text-center text-xs text-muted-foreground hover:border-foreground hover:bg-muted/40">
     <ImagePlus class="size-5"/>
     <span>{imgUploading?(imgProgress||'Uploading…'):r.images.length?'Add photo':'Upload photos'}</span>
     <input type="file" accept="image/jpeg,image/png,image/webp,image/heic,image/heif" multiple class="sr-only" disabled={imgUploading} onchange={uploadProductImages}/>
    </label>
   {/if}
  </div>{/if}
  {#if r.images.length}<div class="hidden gap-2 print:flex">{#each r.images as image,i (image)}<img src={imageSrc(image)} alt={`${r.name} image ${i+1}`} class="h-32 rounded border object-cover"/>{/each}</div>{/if}
  <div class="grid gap-5 sm:grid-cols-[1fr_auto]">
   <dl class="facts">
    <div><dt>Category</dt><dd class="flex items-center gap-1.5">{#if r.category&&categoryColor(company,r.category)}<span class="size-2.5 shrink-0 rounded-full" style:background={categoryColor(company,r.category)}></span>{/if}{r.category||'—'}</dd></div><div><dt>Metal</dt><dd>{r.metal}</dd></div>
    <div><dt>HSN code</dt><dd>{r.hsn||'—'}</dd></div><div><dt>Tax slab</dt><dd>{percent(r.taxBps)}</dd></div>
    <div><dt>Sale rate</dt><dd>{money(gramRatePaise(rateUnits.g,r.saleRatePaise))} / {rateUnits.g}</dd></div><div><dt>Purchase rate</dt><dd>{costPer==='g'?`${money(gramRatePaise(rateUnits.g,costRate))} / ${rateUnits.g}`:`${money(costRate)} / ${costPer}`}{#if !r.purchaseRatePaise&&costRate}<span class="label"> (default of {r.category})</span>{/if}</dd></div>
    <!-- What the stock costs: at the product's purchase rate, or at its category's default price without one. -->
    <div><dt>Total cost</dt><dd>{costRate?money(stockCost(stockTotal(r),piecesOf(r.stocks),costRate)):'No purchase rate or category price'}</dd></div>
    {#if !imit}<div><dt>Sale wastage</dt><dd>{percent(r.saleWastageBps)}</dd></div><div><dt>Purchase wastage</dt><dd>{percent(r.purchaseWastageBps)}</dd></div>{/if}
    <div><dt>Minimum stock</dt><dd>{r.minStockMg?grams(r.minStockMg):'No alert'}</dd></div><div><dt>Total stock</dt><dd>{qtyLabel(stockTotal(r),piecesOf(r.stocks))}</dd></div>
    {#if hold}<div><dt>Pending</dt><dd><OnHold {hold} stock={{mg:stockTotal(r),pcs:piecesOf(r.stocks)}}/></dd></div>{/if}
    <div><dt>Groups</dt><dd>{ownRanges.map(v=>v.path).join(', ')||'—'}</dd></div>
    <!-- Product auto-remove (Settings → Racks): the weight this product's idle stock lines come off at, its own or the default. -->
    <div><dt>Auto-remove</dt><dd>{settings.productClear&&(r.clearMg||settings.productClearMg)?`At or under ${grams(r.clearMg||settings.productClearMg||0)}${r.clearMg?'':' (default)'}, unused ${settings.productClearUnit==='days'?`${settings.productClearAfter} day${settings.productClearAfter===1?'':'s'}`:`${settings.productClearAfter} month${settings.productClearAfter===1?'':'s'}`}`:'Off'}</dd></div>
    {#if r.phones?.length}<div><dt>Mobile / Phone</dt><dd><a class="hover:underline inline-flex items-center gap-1 font-medium text-primary" href={`tel:${r.phones[0].replace(/[^\d+]/g,'')}`}><Phone class="size-3.5"/>{r.phones.join(', ')}</a></dd></div>{/if}
    <div class="sm:col-span-2"><dt>Cost estimate (marginer)</dt><dd>{#if primaryCost}{primaryCost.name}: cost {money(marginTotals(primaryCost).costPaise)} · cash {money(marginTotals(primaryCost).cashBeforeGst)} · {money(marginTotals(primaryCost).cashPrice)} with GST · debit {money(marginTotals(primaryCost).debitBeforeGst)} · {money(marginTotals(primaryCost).debitPrice)} with GST{#if (r.marginers?.length??0)>1}<span class="label"> · {r.marginers?.length} versions</span>{/if}{:else}None yet{/if} <Button size="sm" variant="outline" class="no-print ml-1" href={`/marginer?product=${r.id}`}>Open marginer</Button></dd></div>
   </dl>
   {#if qr}<div class="grid justify-items-center gap-1 self-start rounded-md border p-3 text-center"><img src={qr} alt={`QR code ${r.qrCode}`} class="size-36"/><strong class="text-xs">{r.qrCode}</strong><span class="label max-w-36 truncate">{r.name}</span></div>{/if}
  </div>
  <Tabs.Root bind:value={productView} class="grid gap-3">
   <Tabs.List {@attach slideMark} class="mark-list no-print no-scrollbar relative flex gap-1 overflow-x-auto overflow-y-hidden" aria-label={`${r.name}: stocks, racks, range groups, weight ranges and history`}>
    {#each [['overview','Stocks & details'],['racks','Racks'],['ranges','Range groups'],['weight','Weight ranges'],['batches','Batches'],['history','History']] as [value,label] (value)}<Tabs.Trigger {value} class="shrink-0 rounded-md px-3 py-1.5 text-sm font-medium text-muted-foreground transition-colors hover:text-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
   </Tabs.List>
   <Tabs.Content value="overview" class="grid gap-4">
    <!-- Stock that pending invoices and works will take (or bring): it still counts below until they go through. -->
    {#if hold}<section class="overflow-hidden rounded-md border border-amber-500/50"><h3 class="border-b border-amber-500/50 bg-amber-500/10 px-3 py-2 text-sm font-medium text-amber-800">On pending invoices and works: still counted in the stock below</h3><div class="max-h-72 overflow-y-auto">{@render holdDocs(hold,{mg:stockTotal(r),pcs:piecesOf(r.stocks)})}</div></section>{/if}
    {#if onlyTouch}<div class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-amber-300 bg-amber-50 px-3 py-2 text-sm"><span>Scanned code: showing the {percent(onlyTouch)} stock only{shownStocks.length?'':' (none left at that purity)'}</span><Button variant="link" size="sm" class="h-auto p-0" onclick={()=>go(route.path,true)}>Show all purities</Button></div>{/if}
    {#if imit}<TableMenu rows={menuStocks} menu={stockMenu} class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Stock</th><th class="num">Weight</th><th class="num">Pieces</th><th class="no-print w-0"><span class="sr-only">Print</span></th></tr></thead><tbody>
     {#each shownStocks as s,i}<tr data-menu={i}><td>{s.unfinished?'Unfinished goods':'In stock'}</td><td class="num">{grams(s.weightMg)}</td><td class="num">{(s.pieces??0).toLocaleString('en-IN')}</td><td class="no-print whitespace-nowrap text-right">
      <DropdownMenu.Root>
       <DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} type="button" size="sm" variant="ghost" class="h-7 gap-1"><Printer class="size-3.5"/>Print / Code</Button>{/snippet}</DropdownMenu.Trigger>
       <DropdownMenu.Content align="end" class="min-w-48">
        <DropdownMenu.Item onSelect={()=>printLabels([productLabel(r)]).catch(e=>error=(e as Error).message)}><QrCode/>Print QR code</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>printBarcodeLabels([productLabel(r)]).catch(e=>error=(e as Error).message)}><Barcode/>Print barcode</DropdownMenu.Item>
        <DropdownMenu.Item disabled={!instantReady||instantBusy} onSelect={()=>instantNow('qr',s)}><Zap/>Instant print QR</DropdownMenu.Item>
        <DropdownMenu.Item disabled={!instantReady||instantBusy} onSelect={()=>instantNow('barcode',s)}><Zap/>Instant print barcode</DropdownMenu.Item>
        <DropdownMenu.Separator/>
        <DropdownMenu.Item onSelect={()=>go(`/products/${r.id}/generate-code`)}><Tag/>Generate Barcode</DropdownMenu.Item>
        {#if writable}<DropdownMenu.Separator/>
        <DropdownMenu.Item onSelect={()=>markFinished(s,!!s.unfinished)}><Hammer/>{s.unfinished?'Mark finished (goes on bills)':'Mark unfinished (off bills)'}</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>openAdjust(s,true)}><PackageMinus/>Remove some…</DropdownMenu.Item>
        <DropdownMenu.Item class="text-destructive" onSelect={()=>deleteTouch(s)}><Trash2/>Delete all of this stock</DropdownMenu.Item>{/if}
       </DropdownMenu.Content>
      </DropdownMenu.Root>
     </td></tr>{:else}<tr><td colspan="4" class="label">No stock. Use “Adjust stock” to add weight and pieces.</td></tr>{/each}
    </tbody></Table.Root></TableMenu>
    {:else}<TableMenu rows={menuStocks} menu={stockMenu} class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Purity</th><th class="num">Weight</th><th class="num">Fine (weight × purity)</th><th class="no-print w-0"><span class="sr-only">Print</span></th></tr></thead><tbody>
     {#snippet touchRow(s:Stock,i:number)}<tr data-menu={i} class={s.unfinished?'text-muted-foreground':''}><td class="tabular-nums">{percent(s.touchBps)}</td><td class="num">{grams(s.weightMg)}</td><td class="num">{grams(Math.round(s.weightMg*s.touchBps/10000))}</td><td class="no-print whitespace-nowrap text-right">
      <DropdownMenu.Root>
       <DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} type="button" size="sm" variant="ghost" class="h-7 gap-1"><Printer class="size-3.5"/>Print · {percent(s.touchBps)}</Button>{/snippet}</DropdownMenu.Trigger>
       <DropdownMenu.Content align="end" class="min-w-52">
        <DropdownMenu.Item onSelect={()=>printLabels([productLabel(r,s.touchBps)]).catch(e=>error=(e as Error).message)}><QrCode/>Print QR ({percent(s.touchBps)})</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>printBarcodeLabels([productLabel(r,s.touchBps)]).catch(e=>error=(e as Error).message)}><Barcode/>Print barcode ({percent(s.touchBps)})</DropdownMenu.Item>
        <DropdownMenu.Item disabled={!instantReady||instantBusy} onSelect={()=>instantNow('qr',s)}><Zap/>Instant print QR ({percent(s.touchBps)})</DropdownMenu.Item>
        <DropdownMenu.Item disabled={!instantReady||instantBusy} onSelect={()=>instantNow('barcode',s)}><Zap/>Instant print barcode ({percent(s.touchBps)})</DropdownMenu.Item>
        <DropdownMenu.Separator/>
        <DropdownMenu.Item onSelect={()=>downloadQr(r,touchCode(r,s.touchBps),`${r.qrCode||r.code}-${(s.touchBps/100).toFixed(2)}`).catch(e=>error=(e as Error).message)}><QrCode/>Download QR</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>downloadBarcode(r,touchCode(r,s.touchBps),`${r.qrCode||r.code}-${(s.touchBps/100).toFixed(2)}`).catch(e=>error=(e as Error).message)}><Barcode/>Download barcode</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>go(`/products/${r.id}/generate-code?touch=${s.touchBps}`)}><Tag/>Generate Barcode ({percent(s.touchBps)})</DropdownMenu.Item>
        {#if writable}<DropdownMenu.Separator/>
        <DropdownMenu.Item onSelect={()=>markFinished(s,!!s.unfinished)}><Hammer/>{s.unfinished?'Mark finished (goes on bills)':'Mark unfinished (off bills)'}</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>openAdjust(s,true)}><PackageMinus/>Remove some…</DropdownMenu.Item>
        <DropdownMenu.Item class="text-destructive" onSelect={()=>deleteTouch(s)}><Trash2/>Delete all {percent(s.touchBps)} stock</DropdownMenu.Item>{/if}
       </DropdownMenu.Content>
      </DropdownMenu.Root>
     </td></tr>{/snippet}
     {#each finishedStocks as s,i (s.touchBps)}{@render touchRow(s,i)}{:else}<tr><td colspan="4" class="label">{unfinishedStocks.length?'No finished stock: all of it is still being made.':'No stock. Use “Adjust stock” to add weight at a purity.'}</td></tr>{/each}
     {#if unfinishedStocks.length}<tr><td colspan="4" class="pt-4 font-medium">Unfinished goods <span class="label font-normal">· {qtyLabel(unfinishedStocks.reduce((t,x)=>t+x.weightMg,0),0)}, kept off bills and racks until marked finished</span></td></tr>
     {#each unfinishedStocks as s,i (s.touchBps)}{@render touchRow(s,finishedStocks.length+i)}{/each}{/if}
    </tbody></Table.Root></TableMenu>{/if}
    {#if r.notes}<div><div class="label">Product details</div><p class="whitespace-pre-wrap">{r.notes}</p></div>{/if}
    {#if canRead(store.user?.role??'','dies')}<ProductDies {store} productId={r.id}/>{/if}
    {#if !imit&&canRead(store.user?.role??'','commodities')}<ProductEstimates {store} productId={r.id}/>{/if}
   </Tabs.Content>
   <Tabs.Content value="racks" class="grid gap-2">
    <h3 class="font-medium">Kept on racks{#if racks.length}<span class="label font-normal"> · {qtyLabel(onRacks,onRackPieces)} of {qtyLabel(stockTotal(r),piecesOf(r.stocks))} in stock</span>{/if}</h3>
    <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Rack</th><th>{imit?'Pieces':'Purity'}</th><th class="num">Weight</th></tr></thead><tbody>
     {#each racks as x}<tr><td><a class="hover:underline" href={`/racks/${x.rack.id}`}>{x.rack.name}</a><div class="label">{x.rack.code}</div></td><td class="tabular-nums">{imit?(x.pieces??0):percent(x.touchBps)}</td><td class="num">{grams(x.weightMg)}</td></tr>{:else}<tr><td colspan="3" class="label">Not on any rack.</td></tr>{/each}
    </tbody></Table.Root></div>
   </Tabs.Content>
   <Tabs.Content value="ranges" class="grid gap-2">
    <h3 class="font-medium">Range groups<span class="label font-normal"> · {imit?'each counts the whole stock':'stock at a purity counts in each group whose range holds it; a group without one counts every purity'}</span></h3>
    <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Group</th><th>Counts</th><th class="num">This product</th><th class="num">Whole group</th><th class="num">Minimum</th><th>Status</th></tr></thead><tbody>
     {#each ownRanges as v (v.group.id)}{const mine=$derived(v.members.find(m=>m.product.id===r.id))}<tr><td><a class="hover:underline" href="/products?tab=range">{v.path}</a><div class="label">{v.members.length} product{v.members.length===1?'':'s'}</div></td><td class="tabular-nums">{imit?'Whole stock':viewRange(v)}</td><td class="num">{grams(mine?.held??0)}</td><td class="num">{grams(v.held)}</td><td class="num">{mine?.min?grams(mine.min):'No alert'}</td><td>{#if mine&&isShort(mine)}<PriorityBadge held={mine.held} min={mine.min}/>{:else}<span class="label">In stock</span>{/if}</td></tr>{:else}<tr><td colspan="6" class="label">Not in a group. Make one under Products → Range groups, such as Chain or Chain 50–60, and tick this product.</td></tr>{/each}
    </tbody></Table.Root></div>
   </Tabs.Content>
   <Tabs.Content value="weight" class="grid gap-2">
    {#if (r.weightRanges?.length??0)>0||labelSummary.total.pieces>0}
     <div class="flex flex-wrap items-center justify-between gap-2">
      <h3 class="font-medium">Weight ranges<span class="label font-normal"> · {rangeTypeLabels[rangeTypeOf(r)]} · {labelSummary.total.pieces.toLocaleString('en-IN')} pc{labelSummary.total.pieces===1?'':'s'}{labelSummary.total.netMg?` · ${grams(labelSummary.total.netMg)}`:''}</span></h3>
     </div>
     <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>{rangeTypeOf(r)==='size_to_weights'?'Size':'Weight range'}</th><th>{rangeTypeOf(r)==='size_to_weights'?'Weight / range':'Range & sizes'}</th><th class="num">Pieces</th><th class="num">Net weight</th><th class="no-print w-0"></th></tr></thead><tbody>
      {#each weightRangeRows as g (g.range.id)}
       <tr>
        <td class="font-medium">{g.range.id==='_other'?'Other weights':rangeTypeOf(r)==='size_to_weights'?(g.range.size||'Any size'):(g.range.name||`${grams(g.range.minMg)} – ${g.range.maxMg?grams(g.range.maxMg):'∞'}`)}</td>
        <td class="label tabular-nums">{g.range.id==='_other'?'Unmatched':weightRangeText(g.range,rangeTypeOf(r))}</td>
        <td class="num font-semibold tabular-nums">{labelsBusy&&!g.pieces?'…':g.pieces.toLocaleString('en-IN')}</td>
        <td class="num tabular-nums">{g.netMg?grams(g.netMg):'—'}</td>
        <td class="no-print text-right">{#if g.pieces>0}<Button type="button" size="sm" variant="ghost" class="h-7" onclick={()=>void toggleRangeLabels(g.range.id)}>{rangeOpenId===g.range.id?'Hide':'Labels'}</Button>{/if}</td>
       </tr>
       {#if rangeOpenId===g.range.id}
        <tr><td colspan="5" class="bg-muted/30 p-2">
         {#if rangeListBusy}<span class="label">Loading labels…</span>
         {:else if rangeLabels.length}
          <div class="grid gap-1">
           {#if writable && rangeLabels.length > 1}
            <div class="flex flex-wrap items-center justify-between gap-2 pb-1 text-xs">
             <label class="flex cursor-pointer items-center gap-2"><Checkbox checked={rangeLabels.length>0&&selectedRangeIds.length===rangeLabels.length} onCheckedChange={v=>selectedRangeIds=v?rangeLabels.map(x=>x.id):[]}/>Select all ({rangeLabels.length})</label>
             {#if selectedRangeIds.length}<Button type="button" size="sm" variant="destructive" class="h-6 px-2 text-xs" onclick={()=>void removeSelectedRangeLabels()}><Trash2 class="size-3.5"/>Delete {selectedRangeIds.length}</Button>{/if}
            </div>
           {/if}
           {#each rangeLabels as lbl (lbl.id)}
            <div class="flex flex-wrap items-center justify-between gap-2 rounded border bg-white px-2.5 py-1 text-xs tabular-nums">
             <label class="flex cursor-pointer items-center gap-2">
              {#if writable}<Checkbox checked={selectedRangeIds.includes(lbl.id)} onCheckedChange={v=>selectedRangeIds=v?[...selectedRangeIds,lbl.id]:selectedRangeIds.filter(x=>x!==lbl.id)}/>{/if}
              <span><code>{lbl.tag}</code> · Net {grams(lbl.netMg)}{lbl.grossMg?` (G ${grams(lbl.grossMg)}${lbl.bagMg?` − Bag ${bagWeight(lbl.bagMg)}`:''})`:''}{lbl.touchBps?` · ${percent(lbl.touchBps)}`:''}{lbl.size?` · Size ${lbl.size}`:''}</span>
             </label>
             {#if writable}<Button type="button" size="sm" variant="ghost" class="h-6 px-2 text-destructive" onclick={()=>void removeRangeLabel(lbl)}><Trash2 class="size-3.5"/>Remove</Button>{/if}
            </div>
           {/each}
          </div>
         {:else}<span class="label">No saved labels in this range.</span>{/if}
        </td></tr>
       {/if}
      {/each}
     </tbody></Table.Root></div>
    {:else}
     <p class="label rounded-md border px-3 py-4">No weight ranges configured. Edit this product or open Generate Barcode to add weight ranges.</p>
    {/if}
   </Tabs.Content>
   <Tabs.Content value="batches" class="grid gap-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
     <h3 class="font-medium">Barcode batches<span class="label font-normal"> · {productBatches.length} batch{productBatches.length===1?'':'es'}</span></h3>
     <Button size="sm" variant="outline" onclick={()=>go(`/products/${r.id}/generate-code`)}><Tag data-icon="inline-start"/>Generate Barcode</Button>
    </div>
    {#if batchesBusy}<p class="label">Loading batches…</p>
    {:else if batchesByTouch.length}
     {#each batchesByTouch as [tb, list] (tb)}
      <div class="grid gap-2 rounded-md border p-3">
       <div class="flex items-center justify-between gap-2"><span class="font-medium text-sm">{tb?`Purity ${percent(tb)}`:'All stock'}</span><span class="label text-xs">{list.length} batch{list.length===1?'':'es'}</span></div>
       <div class="grid gap-1.5">
        {#each list as b (b.id)}
         <div class="rounded border bg-white">
          <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 text-xs">
           <div class="flex min-w-0 flex-wrap items-center gap-2">
            <span class="font-medium">{b.name}</span>
            {#if b.notFinished}<Badge variant="outline" class="border-amber-400 bg-amber-50 px-1.5 py-0 text-[10px] text-amber-800">Not finished product</Badge>{/if}
            <span class="label tabular-nums">{b.labelCount} pc{b.labelCount===1?'':'s'} · {grams(b.totalNetMg)}{b.rackName?` · ${b.rackName}`:''}</span>
           </div>
           <div class="flex items-center gap-1">
            {#if writable}<Button type="button" size="sm" variant="ghost" class="h-7 px-2 text-xs" onclick={()=>void toggleBatchFinished(b)}>{b.notFinished?'Mark finished':'Mark not finished'}</Button>{/if}
            <Button type="button" size="sm" variant="ghost" class="h-7 px-2 text-xs" onclick={()=>void toggleProductBatch(b.id)}>{openBatchId===b.id?'Hide':'View all'}</Button>
            {#if writable}<Button type="button" size="sm" variant="ghost" class="h-7 px-2 text-xs text-destructive" onclick={()=>void removeProductBatch(b)}><Trash2 class="size-3.5"/>Delete</Button>{/if}
           </div>
          </div>
          {#if openBatchId===b.id}
           <div class="border-t bg-muted/30 p-2">
            {#if openBatchBusy}<span class="label">Loading barcodes…</span>
            {:else if openBatchLabels.length}
             <div class="grid gap-1.5">
              {#if writable}
               <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
                <label class="flex cursor-pointer items-center gap-2"><Checkbox checked={openBatchLabels.length>0&&selectedBatchLblIds.length===openBatchLabels.length} onCheckedChange={v=>selectedBatchLblIds=v?openBatchLabels.map(x=>x.id):[]}/>Select all ({openBatchLabels.length})</label>
                {#if selectedBatchLblIds.length}<Button type="button" size="sm" variant="destructive" class="h-6 px-2 text-xs" onclick={()=>void deleteDetailBatchLabels(b,[...selectedBatchLblIds])}><Trash2 class="size-3.5"/>Delete {selectedBatchLblIds.length}</Button>{/if}
               </div>
              {/if}
              {#each openBatchLabels as lbl (lbl.id)}
               <div class="flex flex-wrap items-center justify-between gap-2 rounded border bg-white px-2.5 py-1.5 text-xs tabular-nums">
                {#if editBatchLblId===lbl.id}
                 <div class="flex flex-wrap items-center gap-1.5">
                  <code>{lbl.tag}</code>
                  <Input type="number" min="0" step={unitStep(wUnit)} class="h-7 w-22 text-xs" placeholder={`Gross (${wUnit})`} bind:value={editBatchGross}/>
                  <Input type="number" min="0" step={unitStep(wUnit)} class="h-7 w-20 text-xs" placeholder={`Bag (${wUnit})`} bind:value={editBatchBag}/>
                  <Input maxlength={24} class="h-7 w-20 text-xs" placeholder="Size" bind:value={editBatchSize}/>
                 </div>
                 <span class="flex items-center gap-1">
                  <Button type="button" size="sm" variant="outline" class="h-7 px-2 text-xs" disabled={editBatchLblBusy} onclick={()=>void saveDetailBatchLabel(b,lbl)}><Check class="size-3.5"/>Save</Button>
                  <Button type="button" size="sm" variant="ghost" class="h-7 px-2 text-xs" onclick={()=>editBatchLblId=''}>Cancel</Button>
                 </span>
                {:else}
                 <label class="flex cursor-pointer items-center gap-2">
                  {#if writable}<Checkbox checked={selectedBatchLblIds.includes(lbl.id)} onCheckedChange={v=>selectedBatchLblIds=v?[...selectedBatchLblIds,lbl.id]:selectedBatchLblIds.filter(x=>x!==lbl.id)}/>{/if}
                  <span><code>{lbl.tag}</code> · Net {grams(lbl.netMg)}{lbl.grossMg?` (G ${grams(lbl.grossMg)}${lbl.bagMg?` − Bag ${bagWeight(lbl.bagMg)}`:''})`:''}{lbl.size?` · Size ${lbl.size}`:''}</span>
                 </label>
                 {#if writable}
                  <span class="flex items-center gap-1">
                   <Button type="button" size="icon" variant="ghost" class="size-6" title="Edit label" onclick={()=>startEditDetailLabel(lbl)}><Pencil class="size-3.5"/></Button>
                   <Button type="button" size="icon" variant="ghost" class="size-6 text-destructive" title="Delete label" onclick={()=>void deleteDetailBatchLabels(b,[lbl.id])}><Trash2 class="size-3.5"/></Button>
                  </span>
                 {/if}
                {/if}
               </div>
              {/each}
             </div>
            {:else}<span class="label">All barcodes in this batch have been billed or removed.</span>{/if}
           </div>
          {/if}
         </div>
        {/each}
       </div>
      </div>
     {/each}
    {:else}
     <p class="label rounded-md border px-3 py-4">No batches yet. Open Generate Barcode and click Save Batch to group barcodes by purity.</p>
    {/if}
   </Tabs.Content>
   <Tabs.Content value="history" class="grid gap-5">
    {#if productView==='history'&&(canRead(store.user?.role??'','invoices')||canRead(store.user?.role??'','retail'))}<ProductBills product={r} {imit}/>{/if}
    <section class="grid gap-2"><h3 class="font-medium">Stock adjustments</h3>
    {#if historyError}<p class="text-destructive text-sm" role="alert">{historyError}</p>{/if}
    <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Date & time</th><th>By</th><th>Stock adjustment</th></tr></thead><tbody>
     {#each stockHistory as h (h.id)}<tr><td class="whitespace-nowrap tabular-nums">{when(h.at)}</td><td>{h.actor}<div class="label">{h.actorRole||''}</div></td><td>{h.detail}</td></tr>{:else}<tr><td colspan="3" class="label">{historyBusy?'Loading…':'No stock adjustments recorded yet.'}</td></tr>{/each}
    </tbody></Table.Root></div></section>
   </Tabs.Content>
  </Tabs.Root>
 {:else if r.kind==='racks'}
  <div class="grid gap-5 sm:grid-cols-[1fr_auto]">
   <dl class="facts"><div><dt>QR code</dt><dd>{r.qrCode}</dd></div><div><dt>Counts</dt><dd>{rackQtyLabels[rackQtyOf(r,imit)]}{r.box?' · Box, sold whole':''}{r.temp?' · Temporary rack, refills the others':''}</dd></div><div><dt>Total {holds.pieces?'stock':'weight'}</dt><dd>{qtyLabel(r.weightMg,piecesOf(r.rackItems))}</dd></div>{#if r.boxWeightMg}<div><dt>Box weight</dt><dd>{grams(r.boxWeightMg)}</dd></div>{/if}<div><dt>Product lines</dt><dd>{r.rackItems.length}</dd></div><div><dt>Product types</dt><dd>{new Set(r.rackItems.map(i=>i.productId)).size}</dd></div><div><dt>Rack group</dt><dd>{r.group||'—'}</dd></div><div><dt>Low at</dt><dd>{r.minStockMg?grams(r.minStockMg):settings.rackLowMg?`${grams(settings.rackLowMg)} (default)`:'No alert'}</dd></div></dl>
   {#if qr}<div class="grid justify-items-center gap-1 self-start rounded-md border p-3 text-center"><img src={qr} alt={`QR code ${r.qrCode}`} class="size-36"/><strong class="text-xs">{r.qrCode}</strong><span class="label max-w-36 truncate">{r.name}</span></div>{/if}
  </div>
  <!-- The rack is low: what to refill it with, above its stock. -->
  {#if rackRefill}<RackRefill {store} rack={r} info={rackRefill} view="low" {writable} {imit} onall={()=>rackView='refill'}/>{/if}
  {#if addOpen}<section class="no-print grid gap-3 rounded-lg border p-4">
   <div class="flex flex-wrap items-center justify-between gap-2"><h3 class="font-medium">Add stock to this rack</h3><span class="label">{placeOnly?'It goes onto this rack; the product’s stock stays as it is.':imit?'The weight and pieces go onto this rack and into the product’s stock.':holds.weight?`The weight goes onto this rack and into the product’s stock at that purity${holds.pieces?'; pieces are counted on the rack only':''}.`:'The pieces are counted on this rack; the product’s stock (weight) stays as it is.'}</span></div>
   {#if scanDone}<p class="rounded-md bg-muted px-3 py-2">{scanDone}</p>{/if}
   <form class="grid gap-3 sm:grid-cols-[1fr_7rem_8rem_auto] sm:items-end" onsubmit={addToRack}>
    <div class="field"><span class="label">Product: search by name, or type or scan its barcode</span><Combobox label="Product" placeholder="Product name, code or barcode" options={productOptions} search={q=>searchRecords(q,'products').then(rows=>rows.map(x=>x.id))} bind:value={pickId} onchange={pickProduct}/></div>
    {#if !imit}<label class="field"><span class="label">Purity (%)</span><Input id="rack-touch" type="number" min="0.01" max="100" step="0.01" required list="scan-touches" bind:value={scanTouch} onkeydown={touchKey}/></label><datalist id="scan-touches">{#each picked?.stocks??[] as s}<option value={s.touchBps/100}></option>{/each}</datalist>{/if}
    {#if holds.weight}<label class="field"><span class="label">Weight ({wUnit})</span><Input id="rack-weight" type="number" min={holds.pieces?0:unitStep(wUnit)} step={unitStep(wUnit)} required={!holds.pieces} bind:value={scanWeight}/></label>{/if}
    {#if holds.pieces}<label class="field"><span class="label">Pieces</span><Input id="rack-pieces" type="number" min={holds.weight?0:1} step="1" required={!holds.weight} bind:value={scanPieces}/></label>{/if}
    <Button type="submit" disabled={busy}><Plus data-icon="inline-start"/>Add</Button>
   </form>
   <label class="flex items-center gap-2"><Checkbox bind:checked={placeOnly}/>Already in stock: only place it on this rack</label>
   {#if picked}<p class="label">{picked.code} · {picked.metal} · in stock: {picked.stocks.map(stockChip).join(', ')||'none yet'}</p>{/if}
   {#if scanQueue.length}<p class="label">Waiting: {scanQueue.map(id=>products.find(p=>p.id===id)?.name).join(', ')} <Button variant="link" size="sm" class="h-auto p-0 text-current underline" onclick={()=>scanQueue=[]}>clear</Button></p>{/if}
   <ScanPanel target="rack" label={`rack ${r.name}`} {records} onscan={scanned}/>
  </section>{/if}
  {#if shiftOpen}<form class="no-print grid gap-3 rounded-lg border p-4 sm:grid-cols-[1fr_8rem_1fr_auto] sm:items-end" onsubmit={shift}>
   <h3 class="font-medium sm:col-span-4">Shift stock to another rack <span class="label font-normal">· product stock stays the same</span></h3>
   <label class="field"><span class="label">Line on this rack</span><NativeSelect class="w-full" bind:value={shiftLine} onchange={()=>{shiftWeight=shiftItem?toUnit(shiftItem.weightMg,wUnit):undefined;shiftPieces=shiftItem?.pieces||undefined}}>{#each r.rackItems as i,n}<option value={n}>{liveName(i.productId,i.productName)} · {stockChip(i)}</option>{/each}</NativeSelect></label>
   {#if holds.weight}<label class="field"><span class="label">Weight ({wUnit})</span><Input type="number" min={holds.pieces?0:unitStep(wUnit)} max={shiftItem?toUnit(shiftItem.weightMg,wUnit):undefined} step={unitStep(wUnit)} required={!holds.pieces} bind:value={shiftWeight}/></label>{/if}
   {#if holds.pieces}<label class="field"><span class="label">Pieces</span><Input type="number" min="0" max={shiftItem?.pieces??0} step="1" bind:value={shiftPieces}/></label>{/if}
   <div class="field"><span class="label">To rack: name, code or scan</span><Combobox label="To rack" placeholder="Rack name or code" options={otherRacks} bind:value={shiftTo}/></div>
   <Button type="submit" disabled={busy}><ArrowRightLeft data-icon="inline-start"/>Shift</Button>
  </form>{/if}
  <Tabs.Root bind:value={rackView} class="grid gap-3">
   {#if !imit&&holds.weight}<Tabs.List {@attach slideMark} class="mark-list no-print no-scrollbar relative flex gap-1 overflow-x-auto overflow-y-hidden" aria-label="Rack stock and history">
    {#each [['single','In rack now'],['group','Group wise'],...(refillable?[['refill','Re-fill']]:[]),['history','History']] as [value,label] (value)}<Tabs.Trigger {value} class="shrink-0 rounded-md px-3 py-1.5 text-sm font-medium text-muted-foreground transition-colors hover:text-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
   </Tabs.List>{:else}<Tabs.List {@attach slideMark} class="mark-list no-print no-scrollbar relative flex gap-1 overflow-x-auto overflow-y-hidden" aria-label="Rack stock and history">
    {#each [['single','In rack now'],...(refillable?[['refill','Re-fill']]:[]),['history','History']] as [value,label] (value)}<Tabs.Trigger {value} class="shrink-0 rounded-md px-3 py-1.5 text-sm font-medium text-muted-foreground transition-colors hover:text-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
   </Tabs.List>{/if}
   <!-- Product, its touch on a precious metal, and what the rack counts: weight, pieces or both. -->
   <Tabs.Content value="single"><div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Product</th>{#if !imit}<th>Purity</th>{/if}{#if holds.weight}<th class="num">Weight</th>{/if}{#if holds.pieces}<th class="num">Pieces</th>{/if}</tr></thead><tbody>
    {#each r.rackItems as i}{const p=$derived(records.find(x=>x.id===i.productId))}<tr><td><a class="hover:underline" href={`/products/${i.productId}`}>{p?.name??i.productName}</a><div class="label">{[p?.code,p?.metal].filter(Boolean).join(' · ')}</div></td>{#if !imit}<td class="tabular-nums">{percent(i.touchBps)}</td>{/if}{#if holds.weight}<td class="num">{grams(i.weightMg)}</td>{/if}{#if holds.pieces}<td class="num">{(i.pieces??0).toLocaleString('en-IN')}</td>{/if}</tr>{:else}<tr><td colspan="4" class="label">Nothing on this rack yet. Use “Add stock”.</td></tr>{/each}
   </tbody></Table.Root></div></Tabs.Content>
   <Tabs.Content value="group" class="grid gap-2"><div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Product</th><th>Group</th><th>Purity</th><th class="num">Weight</th></tr></thead><tbody>
    {#each grouped as x}<tr><td><a class="hover:underline" href={`/products/${x.productId}`}>{liveName(x.productId,x.lines[0].productName)}</a></td><td>{x.group?groupPath(company.rangeGroups??[],x.group):'No group'}</td><td class="tabular-nums">{x.group?groupRangeLabel(company.rangeGroups??[],x.group):x.lines.map(i=>percent(i.touchBps)).join(', ')}</td><td class="num">{grams(x.lines.reduce((s,i)=>s+i.weightMg,0))}</td></tr>{:else}<tr><td colspan="4" class="label">Nothing on this rack yet. Use “Add stock”.</td></tr>{/each}
   </tbody></Table.Root></div>
   {#if grouped.length&&!grouped.some(x=>x.group)}<p class="label">Groups are range groups: tick these products in one under Products → Range groups.</p>{/if}</Tabs.Content>
   {#if refillable}<Tabs.Content value="refill">{#if rackRefill}<RackRefill {store} rack={r} info={rackRefill} view="all" {writable} {imit}/>{:else}<p class="label rounded-lg border px-3 py-10 text-center">The refills could not be loaded. Open the page again.</p>{/if}</Tabs.Content>{/if}
   <Tabs.Content value="history" class="grid gap-4">
    {#if rackHistoryError}<p class="text-destructive text-sm" role="alert">{rackHistoryError}</p>{/if}
    <div class="grid gap-2">
     <h3 class="font-medium">Past & current products</h3>
     <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Product</th>{#if !imit}<th>Purity</th>{/if}<th>Status</th><th class="num">{holds.pieces?'Last / now qty':'Last / now weight'}</th><th>Last change</th></tr></thead><tbody>
      {#each rackHistory.products as p (p.productId+':'+p.touchBps)}
       <tr>
        <td><a class="hover:underline" href={`/products/${p.productId}`}>{liveName(p.productId,p.productName)}</a>{#if p.productCode}<div class="label">{p.productCode}</div>{/if}</td>
        {#if !imit}<td class="tabular-nums">{p.touchBps?percent(p.touchBps):'—'}</td>{/if}
        <td><span class={['inline-flex rounded-full px-2 py-0.5 text-xs font-medium',p.inRackNow?'bg-emerald-500/10 text-emerald-700':'bg-muted text-muted-foreground']}>{p.inRackNow?'In rack now':'Past / removed'}</span></td>
        <td class="num tabular-nums">{p.inRackNow?qtyLabel(p.currentWeightMg,p.currentPieces):qtyLabel(p.lastWeightMg,p.lastPieces)}</td>
        <td><div>{p.lastDetail||p.lastAction}</div><div class="label">{when(p.lastAt)}</div></td>
       </tr>
      {:else}
       <tr><td colspan={imit?4:5} class="label">{rackHistoryBusy?'Loading history…':'No products recorded on this rack yet.'}</td></tr>
      {/each}
     </tbody></Table.Root></div>
    </div>
   </Tabs.Content>
  </Tabs.Root>
  {#if r.notes}<p class="whitespace-pre-wrap">{r.notes}</p>{/if}
 {:else if r.kind==='invoices'||r.kind==='retail'||r.kind==='estimates'||r.kind==='orders'}
  <!-- An order shows its steps. -->
  {#if r.kind==='orders'}<OrderSteps status={r.status} invoiced={!!r.convertedId}/>{/if}
  <dl class="facts">{#if r.kind==='retail'}<div><dt>Buyer</dt><dd>{r.name}{r.businessName?` · ${r.businessName}`:''}</dd></div><div><dt>Phone</dt><dd>{r.phones.join(', ')||'—'}</dd></div>{#if r.city}<div><dt>City</dt><dd>{r.city}</dd></div>{/if}{:else}<div><dt>{((r.kind==='invoices'||r.kind==='estimates')&&r.type.startsWith('purchase'))||(r.kind==='orders'&&r.type==='purchase')?'Supplier':'Customer'}</dt><dd><a class="hover:underline" href={`/customers/${r.customerId}`}>{r.customerName}</a></dd></div>{/if}{#if r.type!=='retail'}<div><dt>{r.kind==='estimates'?'Valid until':r.kind==='orders'?'Delivery due':'Due date'}</dt><dd>{dateLabel(r.dueDate)}</dd></div>{/if}
   {#if converted&&!r.invoiceIds?.length}<div><dt>Invoice</dt><dd><a class="hover:underline" href={`/invoices/${converted.id}`}>{converted.code}</a></dd></div>{/if}
   <!-- An order invoiced a part at a time lists every invoice that took its lines; the lines left on it are still to make. -->
   {#if r.invoiceIds?.length}<div><dt>{r.invoiceIds.length>1?'Invoices':'Invoice'}</dt><dd class="flex flex-wrap gap-x-2">{#each r.invoiceIds as id (id)}<a class="hover:underline" href={`/invoices/${id}`}>{records.find(x=>x.id===id)?.code||'Open invoice'}</a>{/each}</dd></div>{/if}
   {#if r.kind==='orders'&&r.remind&&r.dueDate}<div><dt>Reminder</dt><dd><a class="hover:underline" href="/reminders">Annex Reminder, due {dateLabel(r.dueDate)}</a></dd></div>{/if}
   {#if r.aesTo}<div><dt>Annex Ecosystem</dt><dd>Sent to {r.aesName}</dd></div>{/if}
   {#if r.affiliateId}{const p=$derived(records.find(x=>x.id===r.affiliateId))}<div><dt>Affiliate partner</dt><dd>{#if p}<a class="hover:underline" href={`/employees/${p.id}`}>{p.name}</a>{:else}A removed partner{/if} · {percent(r.affiliateBps??0)} = {money(Math.abs(r.affiliatePaise??0))}{(r.affiliatePaise??0)<0?' taken back':''}</dd></div>{/if}</dl>
  {#if r.aesTo&&store&&(r.kind==='invoices'||r.kind==='orders')}<AesAccept {store} id={r.id} code={r.code} accept={r.aesAccept} buyer={false} other={r.aesName||r.customerName} {writable}/>{/if}
  {#if r.kind==='invoices'&&r.touchTests}<TouchCard {r} {writable}/>{/if}
  {#if hasLines}{#if toRack&&rackLines.length}<div class="no-print overflow-hidden rounded-lg border" role="group" aria-label="Selected lines">
   <div class="flex items-center justify-between gap-3 border-b bg-muted/60 py-2 pr-2 pl-3"><span class="font-medium tabular-nums">{rackLines.length} selected</span><Button type="button" size="sm" variant="ghost" onclick={()=>rackLines=[]}><X data-icon="inline-start"/>Clear</Button></div>
   <div class="grid gap-3 p-3">{#key rackAll}<GoToRack racks={billRacks} busy={busy||rackBusy} onmove={goToRack} create={mayRack?createRack:undefined} startNew={rackAll} suggest={r.code}/>{/key}
    <p class="label">{r.status==='draft'?'Pending: the rack is noted now; stock and rack change when you confirm the invoice.':'Confirmed: their stock moves to the rack now, at the purity it is stored at.'}</p></div></div>
  {:else if rackable}<div class="no-print flex flex-wrap items-center gap-2"><Button type="button" size="sm" variant="outline" disabled={busy||rackBusy} onclick={rackFromBill}><Warehouse data-icon="inline-start"/>Create a rack from this invoice</Button><span class="label text-sm">All its products go on the new rack. Tick lines below to move only some.</span></div>{/if}
  <div class="overflow-x-auto rounded-md border px-2"><LineTable lines={r.lines} style={lineStyle(r)} unit={unitOf(settings,r.metal)} touched={!imit} bind:selected={()=>toRack?rackLines:undefined,v=>rackLines=v??[]}/></div>
  <dl class="ml-auto grid w-full max-w-xs gap-1 tabular-nums">
   {#if netShown}<div class="flex justify-between font-semibold"><dt>Net weight</dt><dd>{netShown}</dd></div>{/if}
   {#if fine}<div class="flex justify-between"><dt>Fine</dt><dd>{fine}</dd></div>{/if}
   <div class="flex justify-between"><dt>Subtotal</dt><dd>{money(subtotal)}</dd></div>
   {#if r.discountPaise}<div class="flex justify-between"><dt>Discount</dt><dd>−{money(r.discountPaise)}</dd></div>{/if}
   {#if r.noTax}<div class="flex justify-between"><dt>Tax</dt><dd>Without tax</dd></div>{:else}{#each gstRows(r.lines,r.igst) as x}<div class="flex justify-between"><dt>{x.label}</dt><dd>{money(x.paise)}</dd></div>{/each}{/if}
   <div class="flex justify-between border-t pt-1 font-semibold"><dt>Total</dt><dd>{money(r.amountPaise)}</dd></div>
   {#if r.kind==='invoices'||r.kind==='retail'}{#each paid?.methods??[] as [method,paise]}<div class="flex justify-between"><dt>Paid · {method}</dt><dd>{money(paise)}</dd></div>{:else}<div class="flex justify-between"><dt>Paid</dt><dd>{money(r.paidPaise)}</dd></div>{/each}{#if paid?.returned}<div class="label flex justify-between"><dt>Change returned</dt><dd>{money(paid.returned)}</dd></div>{/if}<div class="flex justify-between font-semibold"><dt>Balance due</dt><dd>{money(r.amountPaise-r.paidPaise)}</dd></div>{#if settled&&(settled.paidPaise!==r.paidPaise||settled.paidFineMg>0)}<div class="label flex justify-between gap-3" title="Payments that name no bill pay the bill they match exactly, then the oldest bills first, up to what the party still owes"><dt>Paid by the party's payments</dt><dd>{money(settled.paidPaise)}{settled.paidFineMg?` · ${grams(settled.paidFineMg)} fine`:''}</dd></div><div class="flex justify-between font-semibold"><dt>Still due, payments counted</dt><dd>{money(settled.duePaise)}{settled.dueFineMg?` · ${grams(settled.dueFineMg)} fine`:''}</dd></div>{/if}{/if}
  </dl>
  {#if r.kind==='retail'&&r.pays?.length}<section class="grid gap-2"><h3 class="font-medium">Payments on this bill</h3>
   <ul class="divide-y rounded-md border">{#each r.pays as p (p.id)}<li class="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2">
    <span class="min-w-0 flex-1"><span class="block font-medium tabular-nums">{money(p.amountPaise)}</span><span class="label block">{dateLabel(p.date)} · {p.parts.map(x=>`${x.method} ${money(x.amountPaise)}`).join(' + ')}{p.returnPaise?` · change ${money(p.returnPaise)}`:''}{p.by?` · by ${p.by}`:''}</span></span>
    {#if writable}<Button size="sm" variant="ghost" class="no-print" disabled={!!unpaying} onclick={()=>unpay(p.id)}>{unpaying===p.id?'Taking back…':'Take back'}</Button>{/if}
   </li>{/each}</ul></section>{/if}
  {#if r.balance}{@render balanceFacts()}{/if}
  {:else}<p class="label">{r.kind==='orders'?`Estimated amount ${money(r.amountPaise)}. This order was saved before orders had product lines.`:'No lines.'}</p>{/if}
  {#if r.kind==='orders'&&(writable||r.files?.length)}<OrderFiles order={r} {store} {writable}/>{/if}
 {:else if r.direction==='check'}
  <div class="grid gap-3 sm:grid-cols-3">
   {@render stat('Physical stock',grams(r.weightMg),'Weighed',r.metal)}
   {@render stat('Computer stock',grams(r.bookMg),`On ${dateLabel(r.date)}`)}
   {@render stat('Difference',signedGrams(r.weightMg-r.bookMg),r.weightMg===r.bookMg?'Matches the computer':'Physical minus computer')}
  </div>
  <p class="label">A stock check moves nothing. To correct metal stock, add or remove an entry.</p>
 {:else if r.kind==='commodities'}
  <dl class="facts"><div><dt>Metal and purity</dt><dd>{r.metal} · {r.purity||'—'}</dd></div><div><dt>{r.direction==='out'?'Removed':'Added'}</dt><dd>{grams(r.weightMg)}</dd></div>
   <!-- A settled payment is in no list, so it shows without its link. -->
   <div><dt>Source</dt><dd>{#if payment}Fine payment <a class="hover:underline" href={`/payments/${payment.id}`}>{payment.code}</a> · {r.customerName}{:else if r.paymentId}Fine payment · {r.customerName}{:else}Entered by hand{/if}</dd></div>
   <div><dt>{r.metal} in metal stock now</dt><dd>{grams(metalStock(company,r.metal))}</dd></div></dl>
 {:else if r.kind==='payments'}
  {#if r.aesTo&&store}<AesAccept {store} id={r.id} code={r.code} accept={r.aesAccept} buyer={false} other={r.aesName||r.customerName} {writable}/>{/if}
  <div class="grid gap-3 sm:grid-cols-3">
   {@render stat('Cash',r.amountPaise?money(r.amountPaise):'—',r.amountPaise?r.method:undefined)}
   {#if !imit}{@render stat(`Fine ${r.metal.toLowerCase()}`,r.fineMg?grams(r.fineMg):'—',r.fineMg?`${r.direction==='paid'?'Removed from':'Added to'} metal stock`:undefined,r.metal)}
   {@render stat('Fine cut',r.cutFineMg?money(r.cutPaise):'—',r.cutFineMg?`${grams(r.cutFineMg)} of fine`:undefined)}{/if}
  </div>
  <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Row</th><th>Type</th><th>Detail</th><th class="num">Fine</th><th class="num">Amount</th></tr></thead><tbody>
   {#each partsOf(r) as p,i}<tr><td class="tabular-nums">{i+1}</td><td>{payModes[p.mode]}</td><td>{p.mode==='cash'?p.method:p.mode==='cut'?`${p.weightMg&&p.touchBps?`${grams(p.weightMg)} × ${percent(p.touchBps)} = `:''}${grams(p.fineMg)} × ${unitRate(cutKgPaise(p),rateUnits[shownUnit()])}`:`${p.weightMg&&p.touchBps?`${grams(p.weightMg)} × ${percent(p.touchBps)} purity · `:''}${r.direction==='paid'?'Removed from':'Added to'} metal stock`}</td><td class="num">{p.fineMg?grams(p.fineMg):'—'}</td><td class="num">{p.amountPaise?money(p.amountPaise):'—'}</td></tr>{/each}
  </tbody></Table.Root></div>
  {#if r.cash?.length}<p class="rounded-md bg-muted px-3 py-2">Cash counter: {notesLabel(r.cash)}{r.returnPaise?` · ${money(r.returnPaise)} returned`:''}</p>{/if}
  <dl class="facts"><div><dt>{r.direction==='paid'?'Paid to':'Received from'}</dt><dd><a class="hover:underline" href={`/customers/${r.customerId}`}>{r.customerName}</a></dd></div><div><dt>Parts</dt><dd>{paymentParts(r).map(p=>p.label).join(' + ')||'—'}</dd></div>
   {#if r.invoiceId}<div><dt>Cash against invoice</dt><dd><a class="hover:underline" href={`/invoices/${r.invoiceId}`}>{records.find(x=>x.id===r.invoiceId)?.code||'—'}</a></dd></div>{/if}</dl>
  {#if r.balance}{@render balanceFacts()}{/if}
 {:else}
  <dl class="facts"><div><dt>Amount</dt><dd>{money(r.amountPaise)}</dd></div><div><dt>Category</dt><dd>{r.category}</dd></div>{#if r.method}<div><dt>Method</dt><dd>{r.method}</dd></div>{/if}</dl>
 {/if}
 {#if r.notes&&!['customers','products','racks'].includes(r.kind)}<div><div class="label">Notes</div><p class="whitespace-pre-wrap">{r.notes}</p></div>{/if}
 {#if r.kind==='invoices'||r.kind==='retail'||r.kind==='estimates'}<section class="grid gap-2"><h3 class="flex items-center gap-2 font-medium"><MessageSquare class="size-4"/>Comments ({r.comments.length})</h3>
  {#each r.comments as c (c.id)}<div class="rounded-md border px-3 py-2"><p class="whitespace-pre-wrap">{c.text}</p><div class="label">{c.by} · {when(c.at)}</div></div>{/each}
  {#if writable}<form class="no-print flex gap-2" onsubmit={addComment}><Input aria-label="Add a comment" placeholder="Add a comment" maxlength={1000} required bind:value={commentText}/><Button type="submit" variant="outline" disabled={busy||!commentText.trim()}>Comment</Button></form>{/if}
 </section>{/if}

 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <div class="no-print flex flex-wrap gap-2 border-t pt-4">
  {#if r.kind==='racks'}
   <!-- A rack prints and exports only as its label, at the size in Settings. -->
   <Button variant="outline" onclick={()=>printRackSheets([r],records).catch(e=>error=(e as Error).message)}><Printer data-icon="inline-start"/>Print label</Button>
   <Button onclick={()=>instantNow()} disabled={instantBusy||!instantReady} title={instantReason||'Print the label at once on the computer running AnnexOne Desktop'}><Zap data-icon="inline-start"/>{instantBusy?'Sending…':'Instant Print'}</Button>
   <Button variant="outline" onclick={rackPDF} disabled={pdfBusy}><FileStack data-icon="inline-start"/>{pdfBusy?'Preparing…':'Label PDF'}</Button>
  {:else}
   {#if store&&printsPDF(r)}<Button variant="outline" onclick={()=>sending=true}><Mail data-icon="inline-start"/>Email</Button>{/if}
   {#if r.kind==='invoices'||r.kind==='retail'||r.kind==='payments'}
    <PrintMenuButton
     onPrint={printNow}
     onInstant={()=>instantNow()}
     onPdf={downloadPDF}
     onSlip={hasDeliverySlip(r)?deliverySlip:undefined}
     slipLabel="Print delivery slip"
     instantEnabled={instantReady}
     instantDisabledReason={instantReason}
     busy={busy}
     pdfBusy={pdfBusy}
     instantBusy={instantBusy}
    />
   {:else}
    {#if r.kind==='products'}
     <DropdownMenu.Root>
      <DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} disabled={instantBusy||!instantReady} title={instantReason||'Instant print whole product or one purity (Ctrl+Shift+P)'}><Zap data-icon="inline-start"/>{instantBusy?'Sending…':'Instant Print'}<ChevronDown class="size-3.5 opacity-70"/></Button>{/snippet}</DropdownMenu.Trigger>
      <DropdownMenu.Content align="start" class="min-w-56">
       <DropdownMenu.Item onSelect={()=>instantNow('qr')}><QrCode/>Whole product · QR code</DropdownMenu.Item>
       <DropdownMenu.Item onSelect={()=>instantNow('barcode')}><Barcode/>Whole product · Barcode</DropdownMenu.Item>
       {#if !imit&&r.stocks.length}
        <DropdownMenu.Separator/>
        <div class="label px-2 py-1 text-[11px] font-medium uppercase">One stock purity</div>
        {#each r.stocks as s (s.touchBps)}
         <DropdownMenu.Item onSelect={()=>instantNow('qr',s)}><QrCode/>{percent(s.touchBps)} · QR code</DropdownMenu.Item>
         <DropdownMenu.Item onSelect={()=>instantNow('barcode',s)}><Barcode/>{percent(s.touchBps)} · Barcode</DropdownMenu.Item>
        {/each}
       {/if}
      </DropdownMenu.Content>
     </DropdownMenu.Root>
     <Button variant="outline" onclick={()=>{codeType='qr';codeAsk='print'}}><Printer data-icon="inline-start"/>Print QR code</Button>
     <Button variant="outline" onclick={()=>{codeType='qr';codeAsk='download'}}><Download data-icon="inline-start"/>Download QR code</Button>
     {#if writable}<Button variant="outline" onclick={()=>stockOpen=!stockOpen}><PackagePlus data-icon="inline-start"/>Adjust stock</Button>{/if}
    {:else}
    {#if r.kind==='customers'||r.kind==='employees'}<Button onclick={statement}><BookOpen data-icon="inline-start"/>Statement</Button>{:else}<Button variant="outline" onclick={downloadPDF} disabled={pdfBusy}><FileDown data-icon="inline-start"/>{pdfBusy?'Preparing…':'PDF'}</Button>{/if}
    {#if instant}<Button onclick={()=>instantNow()} disabled={pdfBusy||instantBusy||!instantReady} title={instantReason||'Print at once on the computer running AnnexOne Desktop'}><Zap data-icon="inline-start"/>{instantBusy?'Sending…':'Instant Print'}</Button>{/if}
    <Button variant="outline" onclick={printNow} disabled={pdfBusy}><Printer data-icon="inline-start"/>Print</Button>
    {/if}
   {/if}
   {#if qr&&r.kind!=='products'}<Button variant="outline" href={qr} download={`${r.qrCode||r.code}-qr.png`}><Download data-icon="inline-start"/>QR code</Button><Button variant="outline" onclick={()=>printLabels([productLabel(r)]).catch(e=>error=(e as Error).message)}><Printer data-icon="inline-start"/>Label</Button>{/if}
  {/if}
  <!-- The company's own labels for this kind (Label APIs), filled fresh from the record. -->
  {#each apiLabels(r) as l (l.id)}<Button variant="outline" onclick={()=>instantApiLabel(company,r,l).then(m=>toast.success(m)).catch(e=>toast.error((e as Error).message))} disabled={!instantReady} title={instantReason||`Print ${l.name} at once on the computer running AnnexOne Desktop`}><Tag data-icon="inline-start"/>{l.name}</Button>{/each}
  {#if r.kind==='employees'}<Button variant="outline" onclick={()=>slipOpen=true}><ReceiptText data-icon="inline-start"/>Pay slip</Button>{/if}
  {#if r.kind==='employees'&&writable}<Button href={`/works/new?employee=${r.id}`}><Hammer data-icon="inline-start"/>Add work</Button><Button href={`/wages/new?employee=${r.id}`}><Banknote data-icon="inline-start"/>Pay money</Button>{/if}
  {#if settleable}<Button variant="outline" onclick={()=>settleOpen=true}><Handshake data-icon="inline-start"/>Settlement</Button>{/if}
  {#if writable}
   {#if r.kind==='racks'}<Button onclick={()=>{addOpen=!addOpen;pickId='';scanDone='';scanQueue=[]}}><PackagePlus data-icon="inline-start"/>{addOpen?'Close':'Add stock'}</Button>
    {#if r.rackItems.length}<Button variant="outline" href={`/racks/${r.id}/edit`}><Scale data-icon="inline-start"/>Update stock</Button><Button variant="outline" onclick={()=>{shiftOpen=!shiftOpen;shiftLine=0;shiftWeight=toUnit(r.rackItems[0].weightMg,wUnit);shiftPieces=r.rackItems[0].pieces||undefined;shiftTo=''}}><ArrowRightLeft data-icon="inline-start"/>{shiftOpen?'Close shift':'Shift stock'}</Button>{/if}{/if}
   <!-- A Pending invoice posts nothing; Confirm posts its stock and the party's amount and fine. -->
   {#if r.kind==='invoices'&&r.status==='draft'}<Button disabled={busy} onclick={issue}>Confirm invoice<ArrowRight data-icon="inline-end"/></Button>{/if}
   {#if r.kind==='works'&&r.status==='draft'&&canEdit(r)}<Button href={`/works/${r.id}/edit`}>Finish work<ArrowRight data-icon="inline-end"/></Button>{/if}
   {#if (r.kind==='invoices'||r.kind==='retail')&&['issued','partial'].includes(r.status)}{#if r.type==='retail'}<Button onclick={()=>payOpen=true}><Banknote data-icon="inline-start"/>Take payment</Button>{:else}<Button href={`/payments/new/${r.id}`}><ArrowDownLeft data-icon="inline-start"/>Record payment</Button>{/if}{/if}
   {#if r.kind==='estimates'&&r.status==='draft'}<Button disabled={busy} onclick={()=>run('convert')}>Convert to invoice<ArrowRight data-icon="inline-end"/></Button>{/if}
   {#if r.kind==='orders'&&r.lines.length}<Button variant="outline" onclick={()=>slipNow(false)}><ReceiptText data-icon="inline-start"/>Order slip</Button>{/if}
   {#if hasDeliverySlip(r)}<Button variant="outline" onclick={deliverySlip} disabled={pdfBusy}><Truck data-icon="inline-start"/>Delivery slip</Button>{/if}
   {#if r.kind==='orders'&&['open','in_progress','ready','completed'].includes(r.status)&&!r.convertedId&&r.lines.length}<Button disabled={busy} title={r.type==='purchase'?'Makes a purchase invoice step by step: stock in, owed to the supplier; the order is completed':'Makes a sales invoice step by step: stock out, the customer owes it; the order is completed'} onclick={()=>convertOpen=true}>Convert to invoice<ArrowRight data-icon="inline-end"/></Button>{/if}
   {#if r.kind==='orders'&&next[r.status]}<Button variant={r.status==='ready'?'outline':'default'} disabled={busy} onclick={()=>run('status',{status:next[r.status]})}>Mark {next[r.status].replace('_',' ')}</Button><Button variant="outline" disabled={busy} onclick={()=>run('status',{status:'cancelled'})}>Cancel order</Button>{/if}
   {#if canEdit(r)&&r.kind!=='products'}<Button variant="outline" href={`/${kindPath(r.kind)}/${r.id}/edit`}><Pencil data-icon="inline-start"/>Edit</Button>{:else if r.kind!=='products'}<Button variant="outline" disabled title={editLock(r)}><Pencil data-icon="inline-start"/>Edit</Button>{/if}
   {#if canDelete(r)&&r.kind!=='products'}<Button variant="outline" onclick={()=>archiveOpen=!archiveOpen}><Trash2 data-icon="inline-start"/>Delete</Button>{:else if r.kind!=='products'}<Button variant="outline" disabled title={deleteLock(r)}><Trash2 data-icon="inline-start"/>Delete</Button>{/if}
  {/if}
  {#if r.kind==='products'}<DropdownMenu.Root>
   <DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} variant="outline"><Ellipsis data-icon="inline-start"/>More</Button>{/snippet}</DropdownMenu.Trigger>
   <DropdownMenu.Content align="end" class="min-w-56">
    {#if writable}<DropdownMenu.Item class="justify-start" disabled={!canEdit(r)} title={editLock(r)||undefined} onSelect={()=>{if(canEdit(r))go(`/products/${r.id}/edit`)}}><Pencil/>Edit</DropdownMenu.Item>{/if}
    <DropdownMenu.Item class="justify-start" onSelect={()=>go(`/products/${r.id}/generate-code`)}><Tag/>Generate Barcode</DropdownMenu.Item>
    <DropdownMenu.Separator/>
    <DropdownMenu.Item class="justify-start" onSelect={()=>downloadQr(r).catch(e=>error=(e as Error).message)}><QrCode/>Download QR code</DropdownMenu.Item>
    <DropdownMenu.Item class="justify-start" onSelect={()=>downloadBarcode(r).catch(e=>error=(e as Error).message)}><Barcode/>Download barcode</DropdownMenu.Item>
    <DropdownMenu.Item class="justify-start" onSelect={()=>printLabels([productLabel(r)]).catch(e=>error=(e as Error).message)}><Printer/>Print QR label</DropdownMenu.Item>
    <DropdownMenu.Item class="justify-start" onSelect={()=>printBarcodeLabels([productLabel(r)]).catch(e=>error=(e as Error).message)}><Printer/>Print barcode label</DropdownMenu.Item>
    {#if !imit&&r.stocks.length}
     <DropdownMenu.Separator/>
     <div class="label px-2 py-1 text-[11px] font-medium uppercase">Print single purity</div>
     {#each r.stocks as s (s.touchBps)}
      <DropdownMenu.Item class="justify-start" onSelect={()=>printLabels([productLabel(r,s.touchBps)]).catch(e=>error=(e as Error).message)}><QrCode/>Print QR · {percent(s.touchBps)}</DropdownMenu.Item>
      <DropdownMenu.Item class="justify-start" onSelect={()=>printBarcodeLabels([productLabel(r,s.touchBps)]).catch(e=>error=(e as Error).message)}><Barcode/>Print barcode · {percent(s.touchBps)}</DropdownMenu.Item>
     {/each}
    {/if}
    {#if r.phones?.length}<DropdownMenu.Separator/><DropdownMenu.Item class="justify-start" onSelect={()=>location.href=`tel:${r.phones[0].replace(/[^\d+]/g,'')}`}><Phone/>Call</DropdownMenu.Item>{/if}
    {#if writable}<DropdownMenu.Separator/><DropdownMenu.Item class="justify-start text-destructive" disabled={!canDelete(r)} title={deleteLock(r)||undefined} onSelect={()=>{if(canDelete(r))archiveOpen=!archiveOpen}}><Trash2/>Delete</DropdownMenu.Item>{/if}
   </DropdownMenu.Content>
  </DropdownMenu.Root>{/if}
 </div>
 {#if writable&&deleteLock(r)}<p class="no-print label">{deleteLock(r)}.</p>{/if}
 {#if issueAsk&&issueShort.length}<div class="no-print grid gap-2"><StockShortages shortages={issueShort} unit={wUnit} imitation={imit} code={r.code} {store} editLabel="Edit invoice" onedit={()=>go(`/${kindPath(r.kind)}/${r.id}/edit`)}/><Button class="justify-self-start" variant="ghost" size="sm" onclick={()=>issueAsk=false}>Not now</Button></div>{/if}
 {#if archiveOpen}<div class="no-print flex flex-wrap items-center gap-2 rounded-md border p-3"><p class="w-full">Delete this record? It disappears from lists but stays saved, with its history, in the activity log.{r.kind==='commodities'&&r.direction!=='check'?' Its weight comes off (or back into) metal stock.':''}{isPosted(r)?' What it posted is reversed: stock, the party balance and, for a fine payment, metal stock.':''}{r.kind==='works'||r.kind==='wages'?' The employee’s balance moves back.':''}{r.kind==='works'&&r.removeStock?' Its products’ weight goes back into stock.':''}</p><Button variant="destructive" disabled={busy} onclick={()=>run('archive')}>Delete</Button><Button variant="ghost" onclick={()=>archiveOpen=false}>Keep</Button></div>{/if}
 {#if stockOpen}<form class="no-print grid gap-3 rounded-md border p-3 sm:grid-cols-3" onsubmit={adjust}>
  {#if hasFeature('printing')}<div class="sm:col-span-3"><ScaleBar onF9={applyAdjustScale} unit={wUnit} allowPieces={imit}/></div>{/if}
  <div class="flex flex-wrap items-center gap-2 sm:col-span-3"><ToggleGroup.Root type="single" variant="outline" size="sm" value={adjOut?'out':'in'} onValueChange={v=>{if(v)adjOut=v==='out'}} aria-label="Add to or remove from stock">{#each [['in','Add to stock'],['out','Remove from stock']] as [v,text] (v)}<ToggleGroup.Item value={v}>{text}</ToggleGroup.Item>{/each}</ToggleGroup.Root><span class="label">A minus number removes too.</span></div>
  {#if imit}<label class="grid gap-1.5"><span class="label">Pieces to {adjOut?'remove':'add'}</span><Input id="adjust-pieces" type="number" step="1" inputmode="numeric" placeholder={adjOut?'e.g. 3 or -3':'e.g. 12'} bind:value={adjPieces} oninput={minusPicksRemove}/></label>
  {:else}<label class="grid gap-1.5"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" required list="stock-touches" bind:value={adjTouch}/></label><datalist id="stock-touches">{#each r.stocks as s}<option value={s.touchBps/100}>{grams(s.weightMg)}</option>{/each}</datalist>{/if}
  <label class="grid gap-1.5"><span class="label flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5"><span>Weight ({wUnit}) to {adjOut?'remove':'add'}</span>{#if adjScaleWeight!==null}<button type="button" class="inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.2 text-[11px] font-medium text-amber-700 hover:bg-amber-500/20" onclick={applyAdjustScale} title="Scale: {adjScaleWeight} g. Click or press F9 to insert"><Scale class="size-3"/>Scale: {adjScaleWeight}g (F9)</button>{/if}</span><Input id="adjust-weight" type="number" step={unitStep(wUnit)} required={!imit} placeholder={wUnit==='kg'?(adjOut?'e.g. 1.25 or -1.25':'e.g. 2.5'):adjOut?'e.g. 12.5 or -12.5':'e.g. 250'} bind:value={adjWeight} oninput={minusPicksRemove}/></label>
  {#if adjOut&&mayRack&&adjRacks.length}<label class="grid gap-1.5"><span class="label">Take it off</span><NativeSelect class="w-full" value={adjRack} onchange={e=>adjFrom=(e.currentTarget as HTMLSelectElement).value}>{#each adjRacks as x (x.rack.id)}<option value={x.rack.id} translate="no">{x.rack.name} · {qtyLabel(x.weightMg,x.pieces??0)}</option>{/each}{#if adjLoose.mg||adjLoose.pcs}<option value="">On no rack · {qtyLabel(adjLoose.mg,adjLoose.pcs)}</option>{/if}</NativeSelect></label>{/if}
  <label class="grid gap-1.5"><span class="label">Reason</span><Input name="reason" minlength={3} maxlength={500} required placeholder={adjOut?'e.g. Broken piece sent for melting':'e.g. New stock received'}/></label>
  {#if adjDelta||adjPcs}<p class={['text-sm tabular-nums sm:col-span-3',adjShort?'text-destructive':adjOut?'text-amber-700':'label']} role={adjShort?'alert':undefined}>{#if adjShort}Only {qtyLabel(adjHeld?.weightMg??0,adjHeld?.pieces??0)} in stock{adjAt}: removing {qtyLabel(-adjDelta,-adjPcs)} would put it below zero.{onRacks>0?` (${qtyLabel(onRacks,onRackPieces)} is currently placed on racks; bills or works may have already taken the rest.)`:''}{:else}{adjOut?'Removes':'Adds'} {qtyLabel(Math.abs(adjDelta),Math.abs(adjPcs))}{adjAt}: {qtyLabel(adjHeld?.weightMg??0,adjHeld?.pieces??0)} → {qtyLabel(adjAfter.mg,adjAfter.pcs)} in stock.{adjRanges.length?` Range group${adjRanges.length===1?'':'s'}: ${adjRanges.join(', ')}.`:''}{/if}</p>{/if}
  {#if adjMoves.length}<div class="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-sm text-amber-700 sm:col-span-3"><span>Comes off these racks:</span>{#each adjMoves as m (m.id)}<span class="tabular-nums"><strong translate="no">{m.name}</strong> <span translate="no">{m.was} →</span> {#if m.now}<span translate="no">{m.now}</span>{:else}<span>none left</span>{/if}</span>{/each}</div>{/if}
  <div class="sm:col-span-3"><Button type="submit" variant={adjOut?'destructive':'default'} disabled={busy||adjShort}>{adjOut?'Remove from stock':'Add to stock'}</Button></div>
 </form>{/if}

</div>
{#if payOpen}<PayDialog bind:open={payOpen} invoice={r} {pay} {company}/>{/if}
{#if convertOpen}<OrderConvert {store} order={r} bind:open={convertOpen}/>{/if}
<!-- Which touch a product's QR code (or barcode) is printed or downloaded for. -->
<Dialog.Root open={!!codeAsk} onOpenChange={o=>{if(!o)codeAsk=''}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>{codeAsk==='print'?'Print':'Download'} the code of which purity?</Dialog.Title><Dialog.Description>A purity’s code opens that purity alone when scanned; the whole product’s opens all of its stock.</Dialog.Description></Dialog.Header>
 <ToggleGroup.Root type="single" variant="outline" size="sm" class="justify-start" value={codeType} onValueChange={v=>{if(v)codeType=v as 'qr'|'barcode'}} aria-label="Code type"><ToggleGroup.Item value="qr">QR code</ToggleGroup.Item><ToggleGroup.Item value="barcode">Barcode</ToggleGroup.Item></ToggleGroup.Root>
 <div class="grid gap-2">{#each r.stocks.filter(x=>x.touchBps) as s (s.touchBps)}<Button variant="outline" class="justify-between" onclick={()=>codeFor(s.touchBps)}><span class="tabular-nums">{percent(s.touchBps)}</span><span class="label tabular-nums">{qtyLabel(s.weightMg,s.pieces??0)}</span></Button>{/each}
  <Button variant="outline" class="justify-between" onclick={()=>codeFor()}><span>Whole product</span><span class="label">every purity</span></Button></div>
</Dialog.Content></Dialog.Root>
{#if settleOpen}<SettleDialog bind:open={settleOpen} party={r} docs={r.kind==='customers'?page?.sums.docs:paysIn?{works:works.length,wages:wages.length}:undefined} {settle}/>{/if}
{#if slipOpen}<PaySlips bind:open={slipOpen} {store} employees={[r.id]}/>{/if}
{#if limitsOpen&&store}<LimitsDialog {store} party={r} {metal} {imit} onclose={()=>limitsOpen=false}/>{/if}
{#if store}<SendDocument {store} record={r} bind:open={sending}/>{/if}
