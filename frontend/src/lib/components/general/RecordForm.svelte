<script lang="ts">
 import { rateUnits } from '$lib/rateunit.svelte';
 import StatePicker from './StatePicker.svelte';
 import { tick, untrack, onMount, onDestroy } from 'svelte';
 import { toast } from 'svelte-sonner';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as Dialog from '$lib/components/ui/dialog';
 import { ArrowLeft, Store, Plus, Trash2, ImagePlus, TriangleAlert, Diff, X, Banknote, Coins, Scissors, UserRound, MapPin, Scale, ShieldCheck, Gem, Percent, Package, Layers, Images, StickyNote, ReceiptText, Wallet, ScanLine, Pencil, Network, Search, HardHat, Hammer, HandCoins, Workflow, Printer, Zap, FileDown, Phone, Mail, CheckCircle2, Sparkles, Check, Keyboard as KeyboardIcon, SlidersHorizontal, Warehouse, FlaskConical } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import RateInput from './RateInput.svelte';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import Combobox from './Combobox.svelte';
 import { countPick, mostWanted, productRank, type BillHints } from '$lib/picks';
 import { BillLists } from '$lib/billlists.svelte';
 import { WorkForm, type Figures } from '$lib/workform.svelte';
 import BuyerField from './BuyerField.svelte';
 import FromContacts from './FromContacts.svelte';
 import { buyerByPhone, type RetailBuyer } from '$lib/retailbuyers';
 import ScanPanel from './ScanPanel.svelte';
 import RackPicker from './RackPicker.svelte';
 import GoToRack from './GoToRack.svelte';
 import LineStock from './LineStock.svelte';
 import OnHold from './OnHold.svelte';
 import { heldOut, holdBeside, holdHint } from '$lib/onhold';
 import RetailPriceEditor, { toRows as retailRows, toPrice as retailPriceOf } from './RetailPriceEditor.svelte';
 import WorkProducts, { type WorkRow } from './WorkProducts.svelte';
 import ProcessLink from './ProcessLink.svelte';
 import ProcessPrices, { type PriceChoice, type WorkPrices } from './ProcessPrices.svelte';
 import BalanceChange from './BalanceChange.svelte';
 import LimitBars from './LimitBars.svelte';
 import FineActivity from '../commodities/FineActivity.svelte';
 import LineTable from './LineTable.svelte';
 import TouchGive,{type Given} from '../commodities/TouchGive.svelte';
 import OrderFiles from './OrderFiles.svelte';
 import { sendWaiting } from '$lib/orderfiles';
 import StockShortages from './StockShortages.svelte';
 import PrintMenuButton from './PrintMenuButton.svelte';
 import ScaleBar from './ScaleBar.svelte';
 import { scale } from '$lib/scale.svelte';
 import { api, racksLean, searchRecords } from '$lib/api';
 import { instantOff } from '$lib/printroute';
 import { route } from '$lib/router.svelte';
 import { buildMetalStatement } from '$lib/statement';
 import { findLabel, type Scan } from '$lib/scan';
 import { viewImages } from '$lib/imageview.svelte';
 import { categoryPrice, bagWeight, wageWeight, limitsTitle, limitState, limitUses, blankRecord, normalize, byRangeGroup, rangesOf, rangesAt, inGroupRange, groupPath, groupRangeLabel, groupPaths, inMetal, settingsOf, money, moneyRate, rateRupees, rateSplit, rateToMilli, grams, signedGrams, percent, dateLabel, priceLine, gramRatePaise, retailRate, retailRateMilli, retailLabour, discountShares, fineByMetal, owed, fineOf, invoiceTypes, invoiceSign, imageSrc, stockTotal, suggestTouches, touchTag, bagsLabel, kindLabels, metalKinds, payMethods, payModes, partsOf, fineFrom, roundFine, fineStep, halfAway, stateOf, partyTypeLabels, partyTypeOf, plays, interState, lineTax, unitOf, toUnit, fromUnit, mgPer, weightIn, unitWeight, unitStep, rateToUnit, rateFromUnit, unitRate, cutKgPaise, type WeightUnit, gstRows, workTypes, hasPieces, workOpen, legacyType, today, ownPaise, workUnits, selfCustomer, type WorkPiece, employeeTemplates, isAffiliate, affRuleLabel, rateBasis, type Process, type WorkKey, isImitation, countsPieces, amountOf, piecesOf, qtyLabel, rackQtyOf, rackQtyLabels, type RackQty, type WorkTemplate, type WorkType, type Company, type ERPRecord, type Kind, type Line, type LineInput, type Metal, type PayPart, type ProductLabel, type ProductLabelSummary, type RangeType, type Stock, rangeTypeLabels, rangeTypeOf, matchWeightRange, canRead, canWrite, weightRangeText, hasFeature, canLiveRate, type DeviceInput, retailUnits, type RetailUnit, expenseCategories, incomeCategories, isSelfEmployee, samplesMg, samplesOut, type TouchTest } from '$lib/types';
 import { patterns, upper, validPhone, validEmail, titleWords, title } from '$lib/validate';
 import { gstOf, industryOf, lineSlab, slabLabel, taxFree } from '$lib/industry';
 import { stockShortages, workShortages, type Shortage } from '$lib/stockcheck';
 import { points, pointsOf } from '$lib/touch.svelte';
 import type { AfterSave } from '$lib/rowmenu';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 let {kind, records, behind=[], company, metal, busy, submit, initial, editing=false, addImage, addCustomer, findBusiness, store, goBack}: {kind:Kind;records:ERPRecord[];behind?:Kind[];company:Company;metal:Metal;busy:boolean;submit:(r:ERPRecord|ERPRecord[],after?:AfterSave)=>Promise<ERPRecord|undefined>;initial?:ERPRecord;editing?:boolean;addImage:(file:File)=>Promise<string>;addCustomer:(c:ERPRecord)=>Promise<ERPRecord>;findBusiness:(q:string)=>Promise<{message:string;data:ERPRecord}>;store?:WorkspaceStore;goBack?:()=>void}=$props();
 // The form is created fresh each time its page opens (or the metal changes), so it starts from a copy of the record.
 const start=(()=>({...blankRecord(kind),...$state.snapshot(initial)}) as ERPRecord)();
 // A customer's details, filled in when a business on AnnexOne is found by its username or GSTIN.
 // Who the customer is to the business: a new one starts as a customer; one saved before the choice is both.
 let partyType=$state<'customer'|'vendor'|'both'>(start.id?partyTypeOf(start):'customer');
 let party=$state({name:start.name,phones:start.phones.join(', '),email:start.email,address:start.address,city:start.city,state:start.state,gstin:start.gstin,username:start.username});
 // Saving a business found here confirms it, so a GSTIN match goes without a further check.
 // aesOk is the business the seller has said this customer is: found here, or as it was. It holds for the details that were found with it: another
 // search, or somebody typing other ones, takes it back, and the bills then wait for a yes on the AES page. aesWas is what the form held before the
 // business was found, for "Not this business": party follows what is typed, so that comes back too.
 let aesWas:{party:typeof party;ok:string}|null=null;
 let businessName=$state(start.businessName);
 let aesOk=$state(start.aesOk??'');let aesQuery=$state('');let aesNote=$state('');let aesError=$state('');let aesBusy=$state(false);
 async function findAes(){const q=aesQuery.trim();aesNote='';aesError='';if(!q)return;if(aesWas)aesOk='';aesBusy=true;try{const {message,data:b}=await findBusiness(q);aesWas??={party:{...party},ok:aesOk};party={name:b.name,phones:b.phones.join(', '),email:b.email,address:b.address,city:b.city,state:b.state,gstin:b.gstin,username:b.username};aesOk=b.aesOk??'';aesNote=`${message}. Check these details: saving sends this customer's invoices to this business.`}catch(e){aesError=(e as Error).message}finally{aesBusy=false}}
 function aesTyped(e:Event){const {name,value}=e.target as HTMLInputElement;if(name in party)party[name as keyof typeof party]=value;if(name==='username'||name==='gstin'||(aesWas&&(name==='name'||name==='phones'))){aesOk='';aesNote='';aesWas=null}}
 // A number taken from Contacts counts as typed: the business found here was found with other details.
 let fromContacts=$derived(!!store?.user&&canRead(store.user.role,'customers'));
 function partyFrom({businessName:shop='',...p}:Partial<typeof party>&{businessName?:string}){if(aesWas){aesOk='';aesNote='';aesWas=null}party={...party,...p};businessName=shop}
 function aesDrop(){if(aesWas){party=aesWas.party;aesOk=aesWas.ok}aesWas=null;aesNote=''}
 // New gold or silver records take the metal the app works in; saved ones keep theirs.
 let recordMetal=$derived((editing&&start.metal?start.metal:metal) as Metal);
 // The unit weights are typed in here, and a rate by weight (a bill line's labour, a fine cut) is per: the metal's (Settings →
 // Metals), g or kg. Retail and With Tax lines are priced by the gram and stay in grams. Fixed while the form is open, as the metal is.
 const wUnit=(()=>unitOf(settingsOf(company),(editing&&start.metal?start.metal:metal) as Metal))();
 const lineUnit=(rateType:string):WeightUnit=>rateType==='weight'||rateType==='piece'?wUnit:'g';
 // An imitation metal (Brass) has no touch: no fine, wastage, stock per touch or range groups; stock and racks hold weight and pieces,
 // its payments are cash only and it has no retail bills. The form opens afresh when the metal changes, so this is fixed while it is open.
 const imit=(()=>isImitation(settingsOf(company),(editing&&start.metal?start.metal:metal) as Metal))();
 // An imitation metal counted in pieces (General, Settings → Metal and weights): lines take pieces and a rate per piece, no weight or bags.
 const byPiece=(()=>imit&&countsPieces(settingsOf(company),(editing&&start.metal?start.metal:metal) as Metal))();
 let hasMetal=$derived(metalKinds.includes(kind));
 // What a bill's lines start from: the rates each product was last billed at and how often it is billed, read by the server from the
 // bills before this one (store.hints). The last answer shows at once while a new one comes; the party's own rates stand first.
 const noHints:BillHints={rates:{},billed:{}};
 let hints=$state.raw<BillHints>(untrack(()=>store?.knownHints(recordMetal)??noHints));let partyHints=$state.raw<BillHints>(noHints);
 $effect(()=>{const m=recordMetal;if(!store||!isDocument)return;let gone=false;untrack(()=>store.hints(kind,m,'',start.id)).then(h=>{if(!gone)hints=h}).catch(()=>{/* rates are typed */});return()=>{gone=true}});
 $effect(()=>{const m=recordMetal,id=kind==='retail'?'':customerId;partyHints=store&&id?store.knownHints(m,id):noHints;if(!store||!isDocument||!id)return;let gone=false;
  untrack(()=>store.hints(kind,m,id,start.id)).then(h=>{if(!gone)partyHints=h}).catch(()=>{/* the rates of every bill stand */});return()=>{gone=true}});
 const lastRates=(productId:string,rateType:string)=>[...new Set([...partyHints.rates[productId]?.[rateType]??[],...hints.rates[productId]?.[rateType]??[]])];
 // A new order's photos and documents wait here; they go up once the order is saved.
 let orderFiles=$state.raw<File[]>([]);
 let isDocument=$derived(kind==='invoices'||kind==='retail'||kind==='estimates'||kind==='orders');
 let lines=$state<Line[]>(start.lines.map(l=>({...l,bags:[...l.bags]})));let stockRows=$state<{touch?:number;weight?:number;pieces?:number}[]>(start.id&&start.stocks.length?start.stocks.map(s=>({touch:s.touchBps/100,weight:toUnit(s.weightMg,wUnit),pieces:s.pieces||undefined})):[{}]);let images=$state<string[]>([...start.images]);
 // Saved product: the stock rows' difference from what it held when the form opened, as signed weights per touch.
 let stockReason=$state('');
 // An imitation metal's one line sits at touch 0 and counts pieces too.
 let stockLines=$derived(stockRows.filter(x=>x.touch||x.weight||(imit&&x.pieces)).map(x=>({touchBps:imit?0:Math.round((x.touch||0)*100),weightMg:fromUnit(x.weight,wUnit),...(imit?{pieces:Math.round(x.pieces||0)}:{})})));
 let stockMoves=$derived(!start.id?[]:[...new Set([...start.stocks,...stockLines].map(s=>s.touchBps))].map(t=>{const now=stockLines.find(s=>s.touchBps===t),was=start.stocks.find(s=>s.touchBps===t);return {touchBps:t,weightMg:(now?.weightMg??0)-(was?.weightMg??0),pieces:(now?.pieces??0)-(was?.pieces??0)}}).filter(m=>m.weightMg||m.pieces));
 // Rack lines; inputs show percent and the metal's unit.
 // The range groups this product is in (Products → Range groups): stock at a touch counts in those whose range holds it.
 let ownRanges=$derived(editing&&kind==='products'?rangesOf(company,start.id,recordMetal):[]);
 const rangesFor=(touch:number|undefined)=>touch?ownRanges.filter(g=>inGroupRange(company.rangeGroups??[],g,Math.round(touch*100))):[];
 let rackRows=$state<{productId:string;touch?:number;weight?:number;pieces?:number}[]>(start.rackItems.length?start.rackItems.map(x=>({productId:x.productId,touch:x.touchBps/100,weight:toUnit(x.weightMg,wUnit),pieces:x.pieces||undefined})):[{productId:''}]);
 // A rack counts weight, pieces or both; a box is sold whole by scanning it on a bill and goes once sold.
 let rackQty=$state<RackQty>(rackQtyOf(start,imit));let isBox=$state(!!start.box);let isTemp=$state(!!start.temp);let boxWeight=$state<number|undefined>(start.boxWeightMg?toUnit(start.boxWeightMg,wUnit):undefined);
 let counts=$derived({weight:rackQty!=='piece',pieces:rackQty!=='weight'});
 let rackMany=$state(false);let rackPrefix=$state('A-');let rackFrom=$state<number|undefined>(1);let rackTo=$state<number|undefined>(10);let keepStock=$state(false);
 // Metal stock: add, remove, or a stock check, which sets what was weighed against the computer's stock on its date and moves nothing.
 // ?check opens a stock check, ?out a deduction (the Deduct stock button on the metal stock page).
 let metalDir=$state(!start.id&&route.query.has('check')?'check':!start.id&&route.query.has('out')?'out':start.direction);let metalDate=$state(start.date);
 // An entry is a weight and its purity (100% when blank); its fine, weight × purity, is what it keeps and moves. Purity is kept
 // as "91.6%", and the weight opens as fine ÷ purity (exact back to the same fine); an older entry's label ("999") opens at 100%.
 const startPurity=(()=>{const m=/^(\d+(?:\.\d+)?)%$/.exec(start.purity);const n=m?Number(m[1]):0;return kind==='commodities'&&n>0&&n<100?n:undefined})();
 let metalPurity=$state<number|undefined>(startPurity);
 let metalWeight=$state<number|undefined>(start.id?toUnit(startPurity?Math.round(start.weightMg*10000/Math.round(startPurity*100)):start.weightMg,wUnit):undefined);
 let isCheck=$derived(kind==='commodities'&&metalDir==='check');
 let metalFineMg=$derived(fineFrom(fromUnit(metalWeight,wUnit),isCheck?10000:Math.round((metalPurity||100)*100)));
 // A stock check sets what was weighed against every entry up to its date, so the entries load once one is chosen; the server works the
 // figure it keeps out by itself.
 let bookKept=$derived(!isCheck||!!start.id&&metalDate===start.date);let bookIn=$derived(bookKept||!store||store.has(['commodities']));
 $effect(()=>{if(!bookIn)untrack(()=>void store?.need(['commodities']).catch(e=>toast.error((e as Error).message)))});
 let bookMg=$derived(!isCheck?0:bookKept?start.bookMg:buildMetalStatement(records,recordMetal,{to:metalDate}).closingMg);
 // "Record payment" on an invoice opens this form with that invoice: its party, direction and the amount due.
 const startInvoice=(()=>records.find(x=>x.kind==='invoices'&&x.id===start.invoiceId))();
 // Add work and Pay money on an employee's page name the employee in the address.
 let invoiceId=$state(start.invoiceId);let customerId=$state(startInvoice?.customerId||start.customerId||route.query.get('employee')||'');
 // Retail bills have their own table (kind retail); an invoice of type retail is one made before it, still editable.
 // Orders are a customer's order (sales) or a purchase order to a supplier (purchase; ?type=purchase opens one).
 const startType=(()=>kind==='retail'?'retail':!start.id&&kind==='invoices'&&route.query.has('retail')&&!imit?'retail':!start.id&&kind==='orders'&&route.query.get('type')==='purchase'?'purchase':start.type||'sales')();
 // The GST setup (industry.ts): a business under the composition scheme or not registered charges no GST on what it sells (the API
 // saves those bills without tax whatever is sent); products taxed by price take the setup's slab by one piece's value on each line.
 let gstSet=$derived(gstOf(company));let gstInd=$derived(industryOf(company));
 let invType=$state(startType);let noTax=$state(untrack(()=>!start.id&&kind==='retail'?!!settingsOf(company).retailNoTax:start.noTax));
 let gstFree=$derived(taxFree(gstSet)&&(kind==='retail'||((kind==='invoices'||kind==='estimates')&&(invType==='sales'||invType==='sales_return'))));
 $effect(()=>{if(gstFree&&!noTax)noTax=true});
 let gstNote=$derived(gstSet.scheme==='composition'?'Composition scheme: no GST is charged (a bill of supply). Settings → Business → GST setup.':'Not registered for GST: no GST is charged. Settings → Business → GST setup.');let direction=$state(startInvoice?.type==='purchase'?'paid':start.direction||'received');
 // A retail bill names its customer here: one already saved, or new details saved with the bill.
 const fromCustomer=(c?:ERPRecord)=>({name:c?.name??'',businessName:c?.businessName??'',phones:c?.phones.join(', ')??'',city:c?.city??'',state:c?.state??''});
 const startCustomer=(()=>records.find(x=>x.id===start.customerId))();
 let payParty=$state<'customer'|'vendor'>(startInvoice?.type==='purchase'?'vendor':start.id&&start.direction==='paid'&&startCustomer&&!plays(startCustomer,'vendor')?'customer':'vendor');
 let payFlow=$derived(direction==='received'?'received':payParty==='customer'?'paid-customer':'paid-vendor');
 let shopper=$state((()=>kind==='retail'?{name:start.name,businessName:start.businessName,phones:start.phones.join(', '),city:start.city,state:start.state??''}:fromCustomer(startCustomer))());
 // A retail bill remembers the counter's earlier buyers (lib/retailbuyers.ts): typing a name or number suggests them, picking one fills
 // the buyer, and a full number already billed fills the name, city and state still empty. The server reads them back from the bills
 // (related.rs), so the form opens without those.
 let buyers=$state.raw<RetailBuyer[]>([]);
 $effect(()=>{if(kind==='retail')untrack(()=>void store?.retailBuyers(start.id).then(b=>buyers=b).catch(()=>{/* the buyer is typed */}))});
 let cities=$derived([...new Set(buyers.map(b=>b.city).filter(Boolean))].sort().slice(0,200));
 function pickBuyer(b:RetailBuyer){shopper={name:b.name,businessName:b.businessName,phones:b.phones.join(', '),city:b.city,state:b.state}}
 function phonesTyped(){const b=buyerByPhone(buyers,shopper.phones);if(b){if(!shopper.name.trim())shopper.name=b.name;if(!shopper.city.trim())shopper.city=b.city;if(!shopper.state.trim())shopper.state=b.state}}let discount=$state<number|undefined>(start.discountPaise?start.discountPaise/100:undefined);
 // A payment is rows of cash, fine and fine cut, any number of each. Inputs show rupees and the metal's unit, and a fine cut's
 // rate is per that unit: in kg it is kept a kg (rateKgPaise), exact to the paisa, else a gram (ratePaise).
 // Editing a payment starts from its rows (start.id is set only when a saved record is edited);
 // "Record payment" from an invoice starts with a cash row of the amount due.
 // A fine or fine cut row takes the metal's weight and purity and works out its fine; purity left blank is 100%, so the
 // weight is the fine. A row saved without a weight (at 100%) opens with its fine as the weight.
 type PayRow={mode:PayPart['mode'];amount?:number;method:string;rate?:number;weight?:number;touch?:number};
 const toRow=(p:PayPart):PayRow=>({mode:p.mode,amount:p.mode==='cash'?p.amountPaise/100:undefined,method:p.method||'Cash',rate:p.ratePaise||p.rateMilli||p.rateKgPaise?(p.rateKgPaise?rateToUnit(p.rateKgPaise,wUnit):rateRupees(p.ratePaise,p.rateMilli)):undefined,weight:p.mode==='cash'?undefined:toUnit(p.weightMg||p.fineMg,wUnit)||undefined,touch:p.weightMg&&p.touchBps?p.touchBps/100:undefined});
 let payRows=$state<PayRow[]>(start.id&&start.kind==='payments'?partsOf(start).map(toRow):[{mode:'cash',method:'Cash',amount:startInvoice?(startInvoice.amountPaise-startInvoice.paidPaise)/100:undefined}]);
 // Editing an issued invoice or a payment: the API reverses it first, so balances here leave it out.
 const own=start.id&&start.balance?{customerId:start.customerId,paise:start.balance.afterPaise-start.balance.beforePaise,fineMg:start.balance.afterFineMg-start.balance.beforeFineMg}:undefined;
 // Cash this payment already set against an invoice is free again while it is edited.
 const due=(inv:ERPRecord)=>inv.amountPaise-inv.paidPaise+(start.id&&start.kind==='payments'&&inv.id===start.invoiceId?start.amountPaise:0);
 // Line entry. Inputs show grams, percent and rupees; lines keep milligrams, hundredths of a percent and paise.
 // An order's line may carry the name the party knows the product by, a comment for them and, with touch, the touch it may go up to
 // (Touch to Touch up to: a range), all printed on the order and its slip.
 let lineLabel=$state('');let lineNote=$state('');let lineTouchTo=$state<number|undefined>();
 let lineProduct=$state('');let lineDescription=$state('');let lineWeight=$state<number|undefined>();
 // The line's bag rows, each with a key of its own: a line opened to edit gets fresh rows, so the fields of the first one never keep
 // the blank they showed before the line was opened.
 let bagKey=0;const bagRow=(count?:number,bag?:number)=>({key:++bagKey,count,bag});
 let bagRows=$state<{key:number;count?:number;bag?:number}[]>([bagRow()]);
 // editIndex: the line being changed in the line entry, or −1 while adding a new one.
 let editIndex=$state(-1);
 // The samples of the line being edited that were given for purity, and the points stock is to keep its goods above or below a purity that is
 // not known yet: they stay with it when it is put back.
 let lineTests=$state.raw<TouchTest[]>([]);let linePlus=$state(0);
 let lineTouch=$state<number|undefined>();let lineWastage=$state<number|undefined>();let lineRack=$state('');let lineRateType=$state<'weight'|'piece'>(byPiece?'piece':'weight');let lineRetailUnit=$state<RetailUnit>('');let lineVariant=$state('');let lineRate=$state<number|undefined>();let linePieces=$state<number|undefined>();
 // The purity the line's stock moves at when it differs from the billed touch: bought at 50, stored at 50.50; sold at 51, taken from 50.50.
 let lineStockTouch=$state<number|undefined>();
 // With Tax lines carry their own HSN and GST. Retail: the current fine rate stays for the next line, the day's rate being one.
 let lineHsn=$state('');let lineGst=$state<number|undefined>();let lineFineRate=$state<number|undefined>(start.lines.at(-1)?.fineRatePaise||start.lines.at(-1)?.fineRateMilli?rateRupees(start.lines.at(-1)!.fineRatePaise,start.lines.at(-1)!.fineRateMilli):undefined);
 let bagsOpen=$state(false);
 // rackAuto: the rack came with a suggested touch, so the suggestions stay on all the product's stock.
 let rackAuto=$state(false);
 // Products: public (on shopping links' sites) unless kept off. The sites show and price them; nothing more is set here.
 let sellLinks=$state(!start.sell?.noLinks);
 let formError=$state('');
 // Every error and warning of the form shows as a toast (one at a time of each, so typing does not stack them).
 $effect(()=>{if(formError)toast.error(formError,{id:'form-error'})});let uploading=$state(false);let formEl=$state<HTMLFormElement>();let weightEl=$state<HTMLInputElement|null>(null);
 // Scanned products wait here until the line entry is free; a scanned rack alone becomes the rack for the next lines.
 let scanQueue=$state<Scan[]>([]);let lineTag=$state('');let lineTags=$state<string[]>([]);let lineRemoveRangeId=$state('');let lineRemoveCount=$state(0);let nextRack=$state('');let pairing=$state(false);
 let labelSummaries=$state<Record<string,ProductLabelSummary>>({});let rangeListOpen=$state(false);let rangeLabels=$state<ProductLabel[]>([]);let rangeLabelsBusy=$state(false);let removeBarcodesOpen=$state(false);let selectedRangeLabelIds=$state<string[]>([]);let fineModalOpen=$state(false);
 // Work and work payments take an employee where other documents take a customer.
 let forEmployee=$derived(kind==='works'||kind==='wages');
 // Parties are of the document's metal: each metal has its own customers and employees.
 // v2.21: a bill, an order, an estimate and a payment open before any list is in memory, and lists (BillLists) brings what they need of
 // customers, products and racks: a short list whole behind the open form, and from a long one what is searched for, picked, scanned or
 // on the record already. So do the products a rack's form picks from, and those of a work's rows, once it has a row (v2.27).
 // What else a work's form reads of the works, products and customers there are, the server works out for it (works: WorkForm).
 // Any other list a form picks from loads whole behind the open page (behind: App.svelte, formKinds), and listsIn says it is here. Until
 // then only whole records count: beside a record opened from its page lie rows cut to what that page shows, without stock or balance.
 const billForm=untrack(()=>['invoices','estimates','orders','retail'].includes(kind)),rackForm=untrack(()=>kind==='racks'),workForm=untrack(()=>kind==='works');
 const lists=untrack(()=>store&&(billForm||rackForm||workForm||kind==='payments')?new BillLists(store,recordMetal,kind==='payments'?['customers']:rackForm||workForm?['products']:kind==='retail'?['products','racks']:undefined,workForm):undefined);
 const works=untrack(()=>store&&workForm?new WorkForm(store,recordMetal,start.id):undefined);
 let listsIn=$derived(!store||store.has(behind));
 let customers=$derived((lists&&!forEmployee?lists.customers:records.filter(x=>x.kind===(forEmployee?'employees':'customers')&&!x.part)).filter(x=>inMetal(x,recordMetal)||x.id===start.customerId));
 let products=$derived(lists?.products??records.filter(x=>x.kind==='products'&&!x.part));
 // What the record names comes first, so one being edited has its party's balance, and its lines their tax and stock. A request that
 // fails is left alone here: what it was for is asked for again when it is used, and that says what is wrong.
 const quietly=(p:Promise<unknown>)=>void p.catch(()=>{/* asked for again when it is used */});
 if(lists&&billForm)untrack(()=>quietly(lists.stock(start.lines.map(l=>l.productId))));
 if(lists&&rackForm)untrack(()=>quietly(lists.fetch('products',start.rackItems.map(x=>x.productId))));
 if(lists&&workForm)untrack(()=>{const ids=(start.workItems??[]).map(x=>x.productId??'').filter(Boolean);if(ids.length)quietly(lists.fetch('products',ids))});
 // The party the bill opens with, and each one chosen on it: a balance or a limit in memory from an earlier page may be old by now.
 $effect(()=>{const id=customerId;if(lists&&id&&!workForm)untrack(()=>quietly(lists.fetch('customers',[id])))});
 // What the pickers show before anything is typed: the parties this side of the form takes, and the products billed most.
 $effect(()=>{const side=isVendor?'vendor':'customer';if(lists&&kind!=='retail'&&!rackForm&&!workForm)untrack(()=>quietly(lists.begin('customers',c=>plays(c,side))))});
 if(lists&&(billForm||rackForm))untrack(()=>quietly(lists.begin('products')));
 $effect(()=>{const billed=hints.billed;if(lists&&billForm)untrack(()=>quietly(lists.fetch('products',mostWanted(company.id,billed,50))))});
 // The store keeps whole lists current by itself. What was read of a long one follows after each of its catch-ups: a save on this page
 // (stock added to a line that was short), or a change made elsewhere.
 let caughtUp=untrack(()=>store?.refreshed??0);
 $effect(()=>{const n=store?.refreshed??0;if(!lists||n===caughtUp)return;caughtUp=n;untrack(()=>{quietly(lists.again());if(works)quietly(works.again())})});
 // A new product starts with the GST setup's slab and HSN (and taxed by price, where the setup has a slab by price); a copy keeps its own.
 const freshProduct=untrack(()=>kind==='products'&&!start.id&&!start.name),gstStart=untrack(()=>gstSet);
 let prodHsn=$state(freshProduct?start.hsn||gstStart.hsn:start.hsn);let prodTax=$state<number|undefined>((freshProduct?gstStart.taxBps:start.taxBps)/100);
 let prodByPrice=$state(freshProduct?!!gstStart.priceSlab:!!start.taxByPrice);
 // A bill's lines go on or come off racks of its own metal.
 let racks=$derived((lists?.racks??records.filter(x=>x.kind==='racks')).filter(x=>x.metal===recordMetal));
 let metalProducts=$derived(products.filter(p=>p.metal===recordMetal));
 // Product categories are the company's own list (Settings → Metal and weights → Product categories); typing a new one makes it,
 // and it joins the list when the product is saved. A product keeps a category taken off the list until it is changed.
 let newCats=$state<string[]>([]);
 let newCatColors=$state<Record<string,string>>({});
 // Expenses & Incomes: which one this entry is, and its categories (a saved entry's own stays offered).
 let flow=$state<''|'income'>(start.direction==='income'?'income':'');
 let flowCats=$derived([...(flow==='income'?incomeCategories:expenseCategories),...(start.category&&!(flow==='income'?incomeCategories:expenseCategories).includes(start.category)&&(start.direction==='income')===(flow==='income')?[start.category]:[])]);
 // Products: the retail price a retail bill starts a line with (RetailPriceEditor).
 let retailForm=$state(retailRows(start.retail));
 let rangeType=$state<RangeType>(rangeTypeOf(start));
 let weightRanges=$state<{id:string;name:string;min:number|undefined;max:number|undefined;size:string;sizesText:string}[]>((start.weightRanges??[]).map(w=>({id:w.id||crypto.randomUUID(),name:w.name??'',min:w.minMg?toUnit(w.minMg,unitOf(settingsOf(company),start.metal||metal)):0,max:w.maxMg?toUnit(w.maxMg,unitOf(settingsOf(company),start.metal||metal)):undefined,size:w.size??'',sizesText:(w.sizes??[]).join(', ')})));
 // The product's category, picked in a searchable list (Combobox) and sent with the form.
 let productCategory=$state(untrack(()=>start.category??''));
 let categories=$derived([...(store?.categories??[]),...[start.category,...newCats].filter((c,i,all)=>c&&all.indexOf(c)===i&&!(store?.categories??[]).some(x=>x.toLowerCase()===c.toLowerCase()))]);
 // A rack's form offers the groups the other racks are in, which the racks say without what lies on them. A line shows the name it was saved
 // with until its product is here.
 let otherRacks=$state.raw<ERPRecord[]>([]);let groupNames=$derived(groupPaths(otherRacks.filter(x=>inMetal(x,recordMetal)).map(x=>x.group)));
 if(rackForm)untrack(()=>quietly((store?.has(['racks'])?Promise.resolve(records.filter(x=>x.kind==='racks')):racksLean()).then(rows=>{otherRacks=rows})));
 const nameOnRack=(id:string)=>start.rackItems.find(x=>x.productId===id)?.productName;
 let customer=$derived(customers.find(x=>x.id===customerId));
 // The party of a record being edited can come after the form has opened (lists): what startCustomer set above is then set here.
 let lateParty=!!lists&&!workForm&&!!start.customerId&&!startCustomer;
 $effect(()=>{const c=customer;if(!lateParty||!c)return;lateParty=false;if(c.id!==start.customerId)return;
  untrack(()=>{if(kind==='invoices'&&!shopper.name)shopper=fromCustomer(c);if(kind==='payments'&&start.id&&start.direction==='paid'&&!startInvoice&&!plays(c,'vendor'))payParty='customer'})});
 // A customer's balance here is the document's metal's; an employee's has no metal.
 let basePaise=$derived(customer?amountOf(customer,recordMetal)-(own?.customerId===customer.id?own.paise:0):0);
 let baseFine=$derived(customer?fineOf(customer,recordMetal)-(own?.customerId===customer.id?own.fineMg:0):0);
 // Sales and money received pick customers (and both); purchases and money paid pick vendors (and both). The one already chosen stays.
 let customerOptions=$derived(customers.filter(c=>forEmployee||c.id===customerId||c.id===start.customerId||plays(c,isVendor?'vendor':'customer')).map(c=>({value:c.id,label:c.name+(c.businessName?` · ${c.businessName}`:isSelfEmployee(c)?' · Company':''),hint:[c.phones[0],c.code,owed(amountOf(c,recordMetal),money),!imit&&fineOf(c,recordMetal)?owed(fineOf(c,recordMetal),grams):''].filter(Boolean).join(' · '),text:`${c.name} ${isSelfEmployee(c)?'company ':''}${c.businessName} ${c.phones.join(' ')} ${c.code} ${c.gstin} ${c.address} ${c.city}`,exact:[c.code],searchOnly:isSelfEmployee(c)})));
 // Products on hold: what pending invoices and works hold of each (onhold.ts), the document in this form left out.
 $effect(()=>{if(!store||!['invoices','estimates','orders','retail','works'].includes(kind))return;void store.refreshed;const m=recordMetal;untrack(()=>store!.loadHolds(m).catch(()=>{/* the form works without the tags */}))});
 const holdOf=(p:ERPRecord)=>holdBeside(store?.holdOf(p),start.id);
 const option=(p:ERPRecord)=>({value:p.id,label:`${p.name} · ${p.metal}`,hint:`${p.code}${p.category?` · ${p.category}`:''} · ${qtyLabel(stockTotal(p),piecesOf(p.stocks))} in stock${holdHint(holdOf(p))}`,text:`${p.name} ${p.code} ${p.qrCode} ${p.category} ${p.hsn} ${p.metal}`,exact:[p.qrCode,p.code]});
 // Product pickers also ask the API's vector search, so misspelt names ("paayal") still find products, and so do the party pickers of
 // a bill and a payment. Where the list is long, that search is what brings the records too.
 const productSearch=(q:string)=>lists?lists.find('products',q):searchRecords(q,'products').then(rows=>rows.map(x=>x.id));
 // A work's rows are picked by purity too: "chain 91.6".
 const workSearch=(q:string)=>lists?lists.find('products',q,undefined,true):productSearch(q);
 const customerSearch=lists?(q:string)=>lists.find('customers',q,c=>plays(c,isVendor?'vendor':'customer')):undefined;
 // The closest match comes first in them, then the products searched for and picked most, then the most billed.
 let wanted=$derived(productRank(company.id,hints.billed));
 // Bills and racks take products of their own metal only.
 // db marks them as saved products in the picker, where a name can also be only typed; the lines show the same mark (savedLine).
 let productOptions=$derived(metalProducts.map(p=>({...option(p),db:true})));
 let productIds=$derived(new Set(products.map(p=>p.id)));const savedLine=(l:Line)=>productIds.has(l.productId);
 let rackOptions=$derived(metalProducts.map(option));
 // The party's bills in this metal with something still to pay: the server picks them out when the party is chosen, with the one a
 // saved payment is on, so the form opens without every bill.
 let openBills=$state.raw<ERPRecord[]>([]);
 $effect(()=>{const id=customerId,m=recordMetal;if(kind!=='payments'||!store||!id)return;let gone=false;
  untrack(()=>store.unpaidOf(id,m,start.invoiceId)).then(rows=>{if(!gone)openBills=rows}).catch(e=>{if(!gone)toast.error((e as Error).message)});return()=>{gone=true}});
 // Received money links to a sales invoice, money paid to a vendor links to a purchase invoice, both of this metal.
 let payable=$derived(openBills.filter(x=>x.customerId===customerId&&x.metal===recordMetal&&due(x)>0&&(direction==='paid'?(payParty==='vendor'?['purchase']:[]):['sales','retail']).includes(x.type||'sales')));
 let invoice=$derived(payable.find(x=>x.id===invoiceId));
 let product=$derived(metalProducts.find(x=>x.id===lineProduct));
 let isRetail=$derived(kind==='retail'||(kind==='invoices'&&invType==='retail'));
 // Every record that prints (documents, expenses, metal stock, employees, works, wages, racks) offers Save & Print.
 let printable=$derived(['invoices','retail','estimates','orders','payments','expenses','commodities','employees','works','wages','racks'].includes(kind)&&!(kind==='racks'&&rackMany&&!editing));
 let instantReason=$derived(instantOff(store?.printingDevices));
 let instantReady=$derived(!instantReason);
 let pendingAfterSave=$state<AfterSave|undefined>(undefined);
 function triggerSaveWith(after:AfterSave){pendingAfterSave=after;formEl?.requestSubmit()}
 let scaleTarget = $state<{ kind: string; index?: number; key?: string } | null>(null);
 let hasScaleBar = $derived(isDocument || kind === 'racks' || kind === 'works' || kind === 'products' || kind === 'commodities' || kind === 'payments');
 let stopScaleStream: (() => void) | null = null;
 onMount(() => {
  if (hasScaleBar && hasFeature('printing')) stopScaleStream = scale.acquire();
 });
 onDestroy(() => { stopScaleStream?.(); });
 function scaleReadingGrams(): number | null {
  const mg = scale.deductedWeightMg();
  return mg === null ? null : Number((mg / 1000).toFixed(3));
 }
 let scaleWeight = $derived(scaleReadingGrams());
 const toDisplayWeight = (mg: number, u: WeightUnit) => Number((u === 'kg' ? mg / 1_000_000 : mg / 1000).toFixed(u === 'kg' ? 6 : 3));
 function applyScaleWeight() {
  const r = scale.readF9();
  if (r.error) { toast.error(r.error); return; }
  const pcs = r.pieces;
  const mg = r.weightMg;
  const target = scaleTarget;

  if (isDocument) {
   if (r.field === 'pieces') {
    if (pcs === undefined) { toast.error('Scale reading has no pieces'); return; }
    linePieces = pcs;
    toast.success(`Loaded ${pcs} pcs from scale`, { duration: 1500 });
    return;
   }
   if (mg === undefined) { toast.error('No weight received from scale'); return; }
   if (target?.kind === 'doc-bag' && target.index !== undefined && bagRows[target.index]) {
    bagRows[target.index].bag = toDisplayWeight(mg, wUnit);
    toast.success(`Bag weight ${toDisplayWeight(mg, wUnit)} ${wUnit} loaded from scale`, { duration: 1500 });
    return;
   }
   const u = entry === 'full' ? wUnit : 'g';
   lineWeight = toDisplayWeight(mg, u);
   if (pcs && pcs > 0) linePieces = pcs;
   toast.success(`Weight ${toDisplayWeight(mg, u)} ${u}${pcs ? ` and ${pcs} pcs` : ''} loaded from scale`, { duration: 1500 });
   setTimeout(() => {
    if (!imit) { const el = formEl?.querySelector<HTMLInputElement>('input[list="line-touches"]'); el?.focus(); el?.select(); }
    else { const el = formEl?.querySelector<HTMLInputElement>('input[data-line-rate]'); el?.focus(); el?.select(); }
   }, 50);
   return;
  }

  if (kind === 'racks') {
   const idx = Math.min(Math.max(0, target?.kind === 'rack' ? (target.index ?? 0) : 0), Math.max(0, rackRows.length - 1));
   const row = rackRows[idx];
   if (!row) return;
   if (r.field === 'pieces') {
    if (pcs === undefined) { toast.error('Scale reading has no pieces'); return; }
    row.pieces = pcs;
    toast.success(`Rack row ${idx + 1}: ${pcs} pcs loaded`, { duration: 1500 });
   } else if (mg !== undefined) {
    if (counts.weight) {
     row.weight = toDisplayWeight(mg, wUnit);
     if (counts.pieces && pcs && pcs > 0) row.pieces = pcs;
     toast.success(`Rack row ${idx + 1}: ${row.weight} ${wUnit} loaded`, { duration: 1500 });
    } else if (counts.pieces && pcs !== undefined) {
     row.pieces = pcs;
     toast.success(`Rack row ${idx + 1}: ${pcs} pcs loaded`, { duration: 1500 });
    }
   }
   return;
  }

  if (kind === 'products') {
   const idx = Math.min(Math.max(0, target?.kind === 'stock' ? (target.index ?? 0) : 0), Math.max(0, stockRows.length - 1));
   const row = stockRows[idx];
   if (!row) return;
   if (r.field === 'pieces') {
    if (!imit) { toast.error('Only piece-counted metals take pieces in stock'); return; }
    row.pieces = pcs;
    toast.success(`Stock pieces: ${pcs} loaded`, { duration: 1500 });
   } else if (mg !== undefined) {
    row.weight = toDisplayWeight(mg, wUnit);
    if (imit && pcs && pcs > 0) row.pieces = pcs;
    toast.success(`Stock weight: ${row.weight} ${wUnit} loaded`, { duration: 1500 });
   }
   return;
  }

  if (kind === 'commodities') {
   if (mg === undefined) { toast.error('No weight received from scale'); return; }
   metalWeight = toDisplayWeight(mg, wUnit);
   toast.success(`${recordMetal} weight: ${metalWeight} ${wUnit} loaded`, { duration: 1500 });
   return;
  }

  if (kind === 'payments') {
   const idx = target?.kind === 'pay' && target.index !== undefined ? target.index : payRows.findIndex(p => p.mode !== 'cash');
   const row = payRows[idx];
   if (!row || row.mode === 'cash') { toast.error('Focus a Fine or Fine cut row to insert scale weight'); return; }
   if (mg === undefined) { toast.error('No weight received from scale'); return; }
   row.weight = toDisplayWeight(mg, wUnit);
   toast.success(`Payment row ${idx + 1}: ${row.weight} ${wUnit} loaded`, { duration: 1500 });
   return;
  }

  if (kind === 'works') {
   if (r.field === 'pieces') {
    if (!hasPieces(workType)) { toast.error('This work template does not count pieces'); return; }
    const idx = Math.min(Math.max(0, target?.kind === 'work-piece' ? (target.index ?? 0) : pieceRows.length - 1), Math.max(0, pieceRows.length - 1));
    if (pieceRows[idx] && pcs !== undefined) {
     pieceRows[idx].pieces = pcs;
     toast.success(`Work pieces: ${pcs} loaded`, { duration: 1500 });
    }
    return;
   }
   if (mg === undefined) { toast.error('No weight received from scale'); return; }
   const g = toDisplayWeight(mg, 'g');
   if (target?.kind === 'work-item' && target.index !== undefined && itemRows[target.index]) {
    itemRows[target.index].weight = g;
    toast.success(`Work product ${target.index + 1}: ${g} g loaded`, { duration: 1500 });
    return;
   }
   if (target?.kind === 'work-item-return' && target.index !== undefined && itemRows[target.index]) {
    itemRows[target.index].returnWeight = g;
    toast.success(`Work product ${target.index + 1} return: ${g} g loaded`, { duration: 1500 });
    return;
   }
   let key: WorkKey | undefined = target?.kind === 'work-field' && target.key ? (target.key as WorkKey) : undefined;
   if (!key || !workHas(key)) {
    if (workHas('weightMg') && !workIn.weightMg) key = 'weightMg';
    else if (workHas('returnMg') && !workIn.returnMg) key = 'returnMg';
    else if (workHas('netMg') && !workIn.netMg) key = 'netMg';
    else if (workHas('weightMg')) key = 'weightMg';
   }
   if (key) {
    workIn[key] = g;
    toast.success(`Work weight: ${workIn[key]} g loaded`, { duration: 1500 });
   } else if (itemRows.length) {
    itemRows[0].weight = g;
    toast.success(`Work product 1: ${g} g loaded`, { duration: 1500 });
   }
  }
 }
 // What the line entry asks for: retail, With Tax (name, HSN, qty, rate, GST, amount), or the full weight, touch and bag entry.
 // A tax bill saved with full lines keeps the full entry.
 let entry=$derived<'retail'|'tax'|'full'>(isRetail&&!imit?'retail':(kind==='invoices'||kind==='estimates')&&!noTax&&lines.every(l=>l.rateType==='qty')?'tax':'full');
 let subtotal=$derived(lines.reduce((s,x)=>s+x.amountPaise,0));
 let discountPaise=$derived(isRetail?Math.round((discount||0)*100):0);
 // The party's state decides the tax, so it follows the party chosen, even for lines already added.
 let igst=$derived(!!customer&&interState(company,customer));
 let taxed=$derived.by(()=>{if(noTax&&(kind==='invoices'||kind==='retail'||kind==='estimates'))return [];const shares=discountShares(lines,discountPaise);
  return lines.map((l,i)=>{const taxable=l.amountPaise-shares[i],taxBps=lineSlab(gstSet,l,!!products.find(p=>p.id===l.productId)?.taxByPrice,taxable);return {...l,taxBps,taxPaise:lineTax({amountPaise:taxable,taxBps},igst)}})});
 let tax=$derived(taxed.reduce((s,x)=>s+x.taxPaise,0));
 let total=$derived(subtotal-discountPaise+tax);
 let lineFine=$derived(fineByMetal(lines)[recordMetal]??0);
 let netTotal=$derived(lines.reduce((s,x)=>s+x.netWeightMg,0));
 let weightCheckOpen = $state(false);
 let portCheckMg = $state<number | null>(null);
 let portCheckError = $state('');
 let weightCheckUnit = $derived<WeightUnit>(entry === 'full' ? wUnit : 'g');
 let weightCheckMatch = $derived(portCheckMg !== null && Math.abs(portCheckMg - netTotal) <= 10);
 function openWeightCheck() {
  portCheckMg = null;
  portCheckError = '';
  weightCheckOpen = true;
 }
 function fetchPortTotalWeight() {
  const r = scale.readF9();
  if (r.error || r.field === 'pieces' || r.weightMg === undefined) {
   portCheckMg = null;
   portCheckError = r.error || 'No live weight reading from port';
   toast.error(portCheckError);
   return;
  }
  // A reading that does not match is kept and shown with the difference: OK still closes the check, as the person may
  // know why (a tag left on, a piece weighed apart).
  if (Math.abs(r.weightMg - netTotal) > 10) {
   portCheckMg = r.weightMg;
   portCheckError = `Weight mismatch: real total is ${unitWeight(netTotal, weightCheckUnit)}, port gave ${unitWeight(r.weightMg, weightCheckUnit)} (${r.weightMg > netTotal ? '+' : '−'}${unitWeight(Math.abs(r.weightMg - netTotal), weightCheckUnit)}).`;
   toast.error(portCheckError);
   return;
  }
  portCheckMg = r.weightMg;
  portCheckError = '';
  toast.success(`Total weight matched: ${unitWeight(r.weightMg, weightCheckUnit)}`, { duration: 1500 });
 }
 function confirmWeightCheck() {
  weightCheckOpen = false;
  if (weightCheckMatch) toast.success('Total weight verified');
  else if (portCheckMg !== null) toast.warning(`Closed with a mismatch of ${unitWeight(Math.abs(portCheckMg - netTotal), weightCheckUnit)}`);
 }
 let docSign=$derived(invoiceSign[invType]??1);
 let projected=$derived(customer?basePaise+docSign*total:0);
 // Shown from the moment the party is chosen, and it follows each line added. It warns; the bill can still be saved.
 // The fine balance follows the bill's fine the same way: fine sold is owed to you, fine bought you owe.
 let projectedFine=$derived(customer?baseFine+docSign*lineFine:0);
 let isVendor=$derived(((kind==='invoices'||kind==='estimates'||kind==='orders')&&invType.startsWith('purchase'))||(kind==='payments'&&direction==='paid'&&payParty==='vendor'));
 // Purchases and sales returns bring stock in, so their lines are stored on a rack; the rest take it off one.
 let stockIn=$derived(docSign<0);
 // When taking stock out for a chosen product on an invoice, show only racks that hold that product;
 // when storing stock in or before picking a product, show all racks with holding ones first.
 let rackChoices=$derived.by(()=>{
  const list=racks.map(r=>{const items=r.rackItems.filter(i=>i.productId===lineProduct);return {r,held:items.reduce((s,i)=>s+i.weightMg,0),pieces:items.reduce((s,i)=>s+(i.pieces??0),0),has:items.some(i=>i.weightMg>0||(i.pieces??0)>0)}});
  return (lineProduct&&!stockIn?list.filter(x=>x.has):list).sort((a,b)=>Number(b.has)-Number(a.has));
 });
 // A sale takes its line off a rack; the rack holding the most at a touch goes with that touch.
 let takesRack=$derived((kind==='invoices'||kind==='estimates')&&!stockIn&&!isRetail);
 const heaviestRack=(touchBps:number)=>racks.map(r=>({r,held:r.rackItems.find(i=>i.productId===lineProduct&&i.touchBps===touchBps)?.weightMg??0})).filter(x=>x.held).sort((a,b)=>b.held-a.held)[0]?.r;
 // Touches to offer: the lines of the rack chosen by hand, otherwise all the product's stock.
 let onRack=$derived(lineRack&&!rackAuto?racks.find(r=>r.id===lineRack)?.rackItems.filter(i=>i.productId===lineProduct)??[]:[]);
 // Unfinished stock (still being made) is not offered on bills: only finished touches are suggested.
 let finishedHere=$derived((product?.stocks??[]).filter(s=>!s.unfinished));
 let touches=$derived(suggestTouches<Stock>(onRack.length?onRack:finishedHere));
 let touchPicks=$derived(touches.sorted.slice(0,touches.top));
 // Picking a touch on a bill that takes stock out picks the stock line: changing the billed touch after it still takes from that line.
 function pickTouch(s?:Stock){lineTouch=s?s.touchBps/100:undefined;lineStockTouch=s&&!stockIn&&entry!=='tax'?s.touchBps/100:undefined;if(s&&takesRack&&(rackAuto||!lineRack)){lineRack=heaviestRack(s.touchBps)?.id||'';rackAuto=!!lineRack}}
 // v1.79: invoices and estimates show the picked product's stock (LineStock): its touches, rack group by rack group, and what
 // is on no rack. A line picked there takes its touch and, on a sale, its rack ('' none: stock on no rack); Latest and Highest
 // weight take the rack holding most of that touch, as a touch chip does. Deleting stock there needs the right to edit it.
 let stockPanel=$derived((kind==='invoices'||kind==='estimates')&&!isRetail&&finishedHere.length>0);
 let canStock=$derived(!!store?.user&&canWrite(store.user.role,'products'));let canRack=$derived(!!store?.user&&canWrite(store.user.role,'racks'));
 function pickStock(s:Stock,rackId?:string){if(rackId===undefined&&takesRack)rackAuto=true;pickTouch(s);if(takesRack&&rackId!==undefined){lineRack=rackId;rackAuto=false;rackPicks++}}
 // Counts the racks chosen by hand, so one is not changed when the product's own racks arrive after it (placeLater).
 let rackPicks=0;
 // Typing a touch the product holds takes the stock from that line; any other touch only changes the bill.
 function typedTouch(e:Event){const t=(e.currentTarget as HTMLInputElement).valueAsNumber;if(!stockIn&&product?.stocks.some(s=>s.touchBps===Math.round(t*100)))lineStockTouch=t}
 // Each bag row is a number of bags and the weight of one bag; their total is deducted from the weight.
 // A line whose purity is typed after its points for stock were given is stored that far from it, unless its stock's purity is typed too.
 const lineInput=():LineInput=>{const lr=rateSplit(lineRate),fr=rateSplit(lineFineRate);return {...(lineTests.length?{tests:lineTests}:{}),...(linePlus&&!lineTouch&&!lineStockTouch?{stockPlusBps:linePlus}:{}),description:product?product.name:lineDescription,metal:recordMetal,rackId:isRetail?'':lineRack,rackName:isRetail?'':racks.find(r=>r.id===lineRack)?.name||'',stockTouchBps:entry!=='tax'&&lineStockTouch&&lineStockTouch!==lineTouch?Math.round(lineStockTouch*100):linePlus&&lineTouch&&!lineStockTouch?Math.round(lineTouch*100)+linePlus:0,touchBps:imit?0:Math.round((lineTouch||0)*100),weightMg:imit&&entry==='full'&&lineRateType==='piece'?0:entry==='full'?fromUnit(lineWeight,wUnit):Math.round((lineWeight||0)*1000),bags:!imit?bagRows.filter(b=>b.count||b.bag).map(b=>({count:Math.round(b.count||0),bagWeightMg:fromUnit(b.bag,entry==='full'?wUnit:'g')})):[],wastageBps:entry==='tax'||imit?0:Math.round((lineWastage||0)*100),rateType:entry==='retail'?'retail':entry==='tax'?'qty':lineRateType,pieces:imit&&entry==='full'&&lineRateType==='weight'?0:entry==='full'||imit||(entry==='retail'&&lineRetailUnit)?Math.round(linePieces||0):0,retailUnit:entry==='retail'?lineRetailUnit:undefined,ratePaise:entry==='full'&&lineRateType==='weight'?rateFromUnit(lineRate,wUnit):lr.paise,...(entry==='full'&&lineRateType==='weight'||!lr.milli?{}:{rateMilli:lr.milli}),fineRatePaise:isRetail&&!imit?fr.paise:0,...(isRetail&&!imit&&fr.milli?{fineRateMilli:fr.milli}:{}),hsn:lineHsn.trim(),taxBps:Math.round((lineGst||0)*100)}};
 // Weights typed in kg keep six decimals, a milligram, and those in grams three.
 let bagPlaces=$derived(entry==='full'&&wUnit==='kg'?6:3);
 let bagTotalDisplay=$derived(bagRows.reduce((s,b)=>s+(b.count||0)*(b.bag||0),0));
 const getQuickBag=()=>bagRows.length===1?bagRows[0].bag:Number(bagTotalDisplay.toFixed(bagPlaces));
 const setQuickBag=(v:number|undefined)=>{if(v===undefined||v===null||Number.isNaN(v)||v<=0)bagRows=[bagRow()];else bagRows=[bagRow(bagRows.length===1&&bagRows[0].count?bagRows[0].count:1,v)]};
 const getNetDisplay=()=>lineWeight===undefined&&!bagTotalDisplay?undefined:Number(Math.max(0,(lineWeight||0)-bagTotalDisplay).toFixed(bagPlaces));
 const setNetDisplay=(v:number|undefined)=>{if(v===undefined||v===null||Number.isNaN(v))lineWeight=bagTotalDisplay>0?Number(bagTotalDisplay.toFixed(bagPlaces)):undefined;else lineWeight=Number((Math.max(0,v)+bagTotalDisplay).toFixed(6))};
 let hasLineProd=$derived(!!product||!!lineDescription.trim());
 let draft=$derived(hasLineProd&&(lineWeight||(imit&&linePieces))?priceLine(product??{name:lineDescription,metal:recordMetal,hsn:lineHsn,taxBps:Math.round((lineGst||0)*100)},lineInput()):undefined);
 // Bills that take stock out warn before saving when the stock line holds too little.
 let lineStock=$derived(Math.round(((entry!=='tax'&&lineStockTouch)||lineTouch||0)*100));
 // The range groups a bill line's stock goes to (or comes from): the product's whose range holds the stock touch.
 let lineRanges=$derived(product&&lineStock&&(kind==='invoices'||kind==='retail'||kind==='estimates')?rangesAt(company,product.id,recordMetal,lineStock).map(g=>g.name):[]);
 let stockNote=$derived.by(()=>{if(!product&&lineDescription)return `${lineDescription} is not in your products: stock is not touched.`;if(product&&imit&&!stockIn&&draft){const held=product.stocks[0];return draft.netWeightMg>(held?.weightMg??0)||draft.pieces>(held?.pieces??0)?`Only ${qtyLabel(held?.weightMg??0,held?.pieces??0)} in stock.`:''}
  if(!product||stockIn||!lineStock)return '';const held=product.stocks.find(s=>s.touchBps===lineStock)?.weightMg??0;return draft&&draft.netWeightMg>held?`Only ${grams(held)} in stock at ${percent(lineStock)}.`:''});
 // A bill that takes stock out, line by line, against the product's stock and the line's rack (stockcheck.ts): what is short warns
 // and can be filled from the form, once saving issues the bill (issuing), not while it is drawn up. An issued invoice or a retail
 // bill being edited gives its own stock back first, as the API does.
 const posted=untrack(()=>start.id&&(kind==='retail'||(kind==='invoices'&&start.status!=='draft'))?{type:start.type,lines:start.lines}:undefined);
 // What the lines are counted against. A line whose product or racks are still on their way (BillLists) is not counted yet: nothing is
 // known to be short of it.
 let countedLines=$derived(lists?lines.map(l=>lists.knows([l.productId])?l:{...l,productId:''}):lines);
 let countedIn=$derived(lists?[...lists.products,...lists.racks]:records);
 let shortages=$derived(kind==='invoices'||kind==='retail'?stockShortages(countedLines,countedIn,kind==='retail'?'retail':invType,imit,posted):[]);
 // Enough is there for this bill, yet not once other pending invoices and works take theirs: said under the lines, and saving goes on.
 let heldLines=$derived(store&&(kind==='invoices'||kind==='retail')?heldOut(store.holds[recordMetal]??{},lines.map(l=>l.productId).filter(Boolean),start.id):{});
 let heldShort=$derived(Object.keys(heldLines).length?stockShortages(countedLines,countedIn,kind==='retail'?'retail':invType,imit,posted,heldLines).filter(s=>!s.rack&&!shortages.some(x=>x.key===s.key)):[]);
 let issuing=$state(false);
 const shortError='Not enough stock to issue this bill. Add it under Lines, or change those lines.';
 // Once everything is filled, the save's warning goes with the panel.
 $effect(()=>{if(!shortages.length&&untrack(()=>formError)===shortError)formError=''});
 let shortLines=$derived(issuing?new Set(shortages.flatMap(s=>s.lines)).size:0);
 let sign=$derived(direction==='paid'?-1:1);
 // Each row as the API keeps it: fine = weight × purity (100% when blank, sent as the fine alone), to the metal's decimals; a
 // fine cut's amount is that fine × rate per gram, rounded like the API.
 let parts=$derived(payRows.map((x):PayPart=>{if(x.mode==='cash')return {mode:'cash',amountPaise:Math.round((x.amount||0)*100),method:x.method,fineMg:0,ratePaise:0};
  const kg=x.mode==='cut'&&wUnit==='kg',rateKgPaise=kg?Math.round((x.rate||0)*100):0,rs=rateSplit(x.rate),ratePaise=x.mode!=='cut'?0:kg?halfAway(rateKgPaise/1000):rs.paise,rateMilli=x.mode==='cut'&&!kg?rs.milli:0,weightMg=fromUnit(x.weight,wUnit),touchBps=Math.round((x.touch||100)*100),fineMg=roundFine(fineFrom(weightMg,touchBps),fineStep(recordMetal));
  return {mode:x.mode,amountPaise:kg?halfAway(fineMg*rateKgPaise/1000000):halfAway(fineMg*rateToMilli(x.rate)/10000),method:'',fineMg,ratePaise,...(rateMilli?{rateMilli}:{}),...(kg?{rateKgPaise}:{}),...(touchBps!==10000?{weightMg,touchBps}:{})}}));
 const payTotal=(mode:PayPart['mode'],key:'amountPaise'|'fineMg')=>parts.filter(p=>p.mode===mode).reduce((s,p)=>s+p[key],0);
 let cashPaise=$derived(payTotal('cash','amountPaise'));let fineMg=$derived(payTotal('fine','fineMg'));let cutMg=$derived(payTotal('cut','fineMg'));let cutPaise=$derived(payTotal('cut','amountPaise'));
 let cashMethods=$derived([...new Set(parts.filter(p=>p.mode==='cash'&&p.amountPaise).map(p=>p.method))].join(', '));
 // A minus row goes the other way: money or fine given back on a received payment (they paid too much), or returned to you on a paid
 // one. It is allowed, with a warning on the row and in the summary. ± flips a row's sign, for phone keypads without a minus.
 const minus=(p:PayPart)=>p.mode==='cash'?p.amountPaise<0:p.fineMg<0;
 let anyMinus=$derived(parts.some(minus));
 function flip(row:PayRow){if(row.mode==='cash'){if(row.amount)row.amount=-row.amount}else if(row.weight)row.weight=-row.weight}
 const back=(p:PayPart)=>{const them=customer?.name??(isVendor?'the vendor':'the customer'),got=direction==='received';
  if(p.mode==='cash')return got?`Minus: ${money(-p.amountPaise)} given back to ${them}, so ${them} owes that much more.`:`Minus: ${money(-p.amountPaise)} returned by ${them}, so you owe that much more.`;
  if(p.mode==='fine')return got?`Minus: ${grams(-p.fineMg)} fine given back to ${them}; it leaves metal stock and ${them} owes that fine again.`:`Minus: ${grams(-p.fineMg)} fine returned by ${them}; it comes into metal stock and you owe that fine again.`;
  return `Minus fine cut: undoes a cut of ${grams(-p.fineMg)} (${money(-p.amountPaise)}): the fine goes back on the fine balance and the amount comes off the ₹ balance.`};
 // Same signs as the API: cash received lowers what they owe; a fine cut turns their fine into an amount.
 let afterPaise=$derived(customer?basePaise-sign*cashPaise+sign*cutPaise:0);
 // A new payment's cash sets itself against the open invoice it pays: the one whose due it equals, else the only one open
 // when it fits. Without the link the invoice would stay unpaid (here and on the buyer's AES page) though the party paid it.
 // Choosing in the list, Not linked included, keeps that choice.
 let linkChosen=$state(!!start.id||!!start.invoiceId);
 $effect(()=>{const cash=cashPaise,list=payable;if(kind!=='payments')return;untrack(()=>{if(linkChosen)return;
  const fit=list.find(x=>due(x)===cash)??(list.length===1&&cash>0&&cash<=due(list[0])?list[0]:undefined);invoiceId=cash>0&&fit?fit.id:''})});
 let afterFine=$derived(customer?baseFine-sign*(fineMg+cutMg):0);
 // The party's limits at what this bill or payment leaves them at. The room left shows in the summary as the lines are added, whether
 // or not the balance before and after does: amber when little of it remains, red once a limit is passed. Payments too, as money or fine
 // given back can take the party past a debit limit.
 let limitsAfter=$derived((kind==='invoices'||kind==='payments')&&customer?limitUses(customer,recordMetal,kind==='payments'?afterPaise:projected,imit?0:kind==='payments'?afterFine:projectedFine):[]);
 let limitAfter=$derived(limitState(limitsAfter));
 let limitHead=$derived.by(()=>{const over=limitAfter==='over';if(kind==='payments')return cashPaise||fineMg||cutMg?over?'Over the limit after this payment':'Near the limit after this payment':over?'Over the limit':'Near the limit';
  return lines.length?over?'Over the limit after this bill':'Near the limit after this bill':over?'Over the limit':'Near the limit'});
 // A work entry: inputs show grams and rupees, by field; its type works out the rest, as the API does. The company's templates name
 // the types (Wax on net weight × rate); the employee's own templates are offered. Entries from before templates name only a type.
 let workType=$state<WorkType>((legacyType(start.type) as WorkType)||'weight');let templateId=$state(start.templateId??'');let workName=$state(start.name);
 let template=$derived(workTypes[workType]);
 let templates=$derived(employeeTemplates(company,customer));
 // Each number field's input shows grams or rupees; the record keeps milligrams and paise.
 const scaleOf:Record<string,number>={grams:1000,rupees:100};
 let workIn=$state<Record<string,number|undefined>>({weightMg:start.weightMg?start.weightMg/1000:undefined,returnMg:start.returnMg?start.returnMg/1000:undefined,netMg:start.netMg?start.netMg/1000:undefined,ratePaise:start.ratePaise||start.rateMilli?rateRupees(start.ratePaise,start.rateMilli):undefined});
 // What the type's inputs hold, in the record's units; a field the type does not show counts as nothing.
 let workNum=$derived(Object.fromEntries((template?.fields??[]).filter(f=>!f.worked&&scaleOf[f.type]).map(f=>[f.key,Math.round((workIn[f.key]||0)*scaleOf[f.type])])) as Partial<Record<WorkKey,number>>);
 function pickTemplate(t:WorkTemplate,employee=customerId){const was=(company.workTemplates??[]).find(x=>x.id===templateId);if(t.id!==templateId)unfill();templateId=t.id;workType=t.type;if(!workName.trim()||workName===was?.name)workName=t.name;fillFrom(lastOf(t.id,employee))}
 // A row's cRate: what the process's customer pays a piece of it (rupees, as its rate), when the work has its own prices (see ProcessPrices).
 let pieceRows=$state<{name:string;pieces?:number;rate?:number;cRate?:number}[]>((start.pieceRows??[]).map(p=>({name:p.name,pieces:p.pieces,rate:rateRupees(p.ratePaise,p.rateMilli),cRate:rateRupees(p.customerRatePaise,p.customerRateMilli)||undefined})));
 // Product rows, on every template (optional): the products the employee took, picked from products or typed by name. With removeStock
 // ticked the API takes the picked ones' weights off stock; workGiven is what the saved work took, in stock again while it is edited (a
 // work from before v1.83, without stockFull, took weight − return of a row with a return weight).
 let itemRows=$state<WorkRow[]>((start.workItems??[]).map(p=>({productId:p.productId??'',name:p.name,weight:p.weightMg/1000,returnWeight:p.hasReturn?(p.returnMg??0)/1000:undefined,touch:p.touchBps?p.touchBps/100:undefined})));
 // Most works name no product, so the products are asked for with the first row.
 let rowsBegun=false;$effect(()=>{if(lists&&workForm&&itemRows.length&&!rowsBegun){rowsBegun=true;untrack(()=>quietly(lists.begin('products')))}});
 let removeStock=$state(start.id?!!start.removeStock:(()=>{try{return localStorage.getItem('annexprime:work-remove-stock')==='1'}catch{return false}})());
 const workGiven=start.removeStock&&start.status!=='draft'?(start.workItems??[]).reduce<Record<string,number>>((m,p)=>{if(p.productId){const k=`${p.productId}|${p.touchBps}`;m[k]=(m[k]??0)+(p.hasReturn&&!start.stockFull?(p.weightMg-(p.returnMg??0)):p.weightMg)}return m},{}):{};
 // What the rows would take that is not in stock: shown under them at once, each with its stock to add (StockShortages), as an invoice
 // does. Saving stops there the first time; saving again sends the work, and the API decides.
 let workShort=$derived(kind==='works'&&removeStock?workShortages(itemRows.map(r=>({productId:r.productId,touchBps:imit?0:Math.round((r.touch||0)*100),weightMg:Math.round((r.weight||0)*1000)})),metalProducts,imit,workGiven):[]);
 // The same for a work: what other pending documents hold of its products counts as gone.
 let heldRows=$derived(kind==='works'&&removeStock&&store?heldOut(store.holds[recordMetal]??{},itemRows.map(r=>r.productId).filter(Boolean),start.id):{});
 let workHeld=$derived(Object.keys(heldRows).length?workShortages(itemRows.map(r=>({productId:r.productId,touchBps:imit?0:Math.round((r.touch||0)*100),weightMg:Math.round((r.weight||0)*1000)})),metalProducts,imit,Object.fromEntries([...new Set([...Object.keys(workGiven),...Object.keys(heldRows)])].map(k=>[k,(workGiven[k]??0)-(heldRows[k]?.mg??0)]))).filter(s=>!workShort.some(x=>x.key===s.key)):[]);
 let workWarned=false;const workShortError='Not enough stock for this work. Add it under the products, lower the weight, or untick Remove the weight from stock.';
 $effect(()=>{if(!workShort.length){workWarned=false;if(untrack(()=>formError)===workShortError)formError=''}});
 function editWorkRow(i:number){const box=formEl?.querySelector<HTMLInputElement>(`input[aria-label="Weight of work product ${i+1}"]`);box?.focus();box?.select()}
 $effect(()=>{if(hasPieces(workType)&&!pieceRows.length)pieceRows.push({name:'',pieces:undefined,rate:undefined})});
 const liveRows=()=>pieceRows.filter(p=>p.pieces||p.rate||p.name.trim());
 const pieceOut=():WorkPiece[]=>liveRows().map(p=>{const rs=rateSplit(p.rate),cs=rateSplit(p.cRate);return {name:titleWords(p.name),pieces:Math.round(p.pieces||0),ratePaise:rs.paise,...(rs.milli?{rateMilli:rs.milli}:{}),amountPaise:Math.round(Math.round(p.pieces||0)*rateToMilli(p.rate)/10),...(p.cRate?{customerRatePaise:cs.paise,...(cs.milli?{customerRateMilli:cs.milli}:{})}:{})}});
 const itemOut=()=>itemRows.filter(p=>p.weight||p.productId||p.name.trim()).map(p=>{const hasReturn=removeStock&&p.returnWeight!==undefined&&p.returnWeight!==null&&!Number.isNaN(p.returnWeight);const returnMg=hasReturn?Math.round((p.returnWeight||0)*1000):0;return {...(p.productId?{productId:p.productId}:{}),name:titleWords(p.name),weightMg:Math.round((p.weight||0)*1000),...(hasReturn?{hasReturn:true,returnMg}:{}),touchBps:imit?0:Math.round((p.touch||0)*100)}});
 // The products' total fills the weight (and product return weights fill return weight), until a different total is typed directly.
 let itemsMg=$derived(itemOut().reduce((s,p)=>s+p.weightMg,0));let autoWeight=(start.workItems??[]).reduce((s,p)=>s+p.weightMg,0);
 $effect(()=>{const mg=itemsMg;if(kind!=='works')return;untrack(()=>{const now=Math.round((workIn.weightMg||0)*1000);if(mg&&(!now||now===autoWeight)){workIn.weightMg=mg/1000;autoWeight=mg}})});
 let itemsReturnMg=$derived(removeStock&&itemOut().some(p=>p.hasReturn)?itemOut().reduce((s,p)=>s+(p.hasReturn?(p.returnMg??0):0),0):0);let autoReturn=start.removeStock?(start.workItems??[]).reduce((s,p)=>s+(p.hasReturn?(p.returnMg??0):0),0):0;
 $effect(()=>{const hasAny=removeStock&&itemOut().some(p=>p.hasReturn);const mg=itemsReturnMg;if(kind!=='works'||!hasAny)return;untrack(()=>{const now=Math.round((workIn.returnMg||0)*1000);if(!now||now===autoReturn){workIn.returnMg=mg/1000;autoReturn=mg}})});
 let workRateSplit=$derived(rateSplit(workIn.ratePaise));
 let workOut=$derived(template?.price({weightMg:workNum.weightMg??0,returnMg:workNum.returnMg??0,netMg:workNum.netMg??0,ratePaise:workRateSplit.paise,rateMilli:workRateSplit.milli,pieceRows:hasPieces(workType)?pieceOut():[]},recordMetal));
 const workHas=(key:WorkKey)=>!!template?.fields.some(f=>f.key===key&&!f.worked);
 // Unfinished while what it is paid on is blank (net weight, pieces, or the return weight on a difference work): saved so, it shows at the top of
 // Works with the days it should take. Finishing a work saved unfinished fills its return date with today, which teaches those days; a work
 // entered finished may be given one (blank: it teaches nothing).
 let openNow=$derived(workOpen(workType,{netMg:workNum.netMg,returnMg:workNum.returnMg,pieceRows:hasPieces(workType)?pieceOut():[]}));
 let doneDate=$state(start.doneDate??'');
 $effect(()=>{if(kind==='works'&&start.open&&!openNow)untrack(()=>{if(!doneDate)doneDate=today()})});
 const waitingOn=(t:WorkType)=>t==='piece'?'its pieces':t==='both'?'its net weight and pieces':t==='diff'?'its return weight':'its net weight';
 // The last work on a template: the employee's own, else anyone's, so a template's rate fills in before the employee has worked on it.
 const lastOf=(tid:string,employee:string)=>works?.last(tid,employee);
 // A new work takes what the employee's last work of the template had that stays the same from work to work: the rate, the work's name
 // and its rows' names and rates (their pieces are typed new). Weights are never copied, and nothing already typed is replaced. An edit
 // keeps what was saved. auto: what the last fill put in, so picking another employee takes it out again where it was not changed since.
 let auto:{rate?:number;name?:string;rows?:boolean}={};
 function fillFrom(w?:Figures){
  if(!w||start.id)return;
  if(w.ratePaise&&workIn.ratePaise===undefined)workIn.ratePaise=auto.rate=rateRupees(w.ratePaise);
  if(w.name&&(!workName.trim()||(company.workTemplates??[]).some(t=>t.name===workName)))workName=auto.name=w.name;
  if(w.pieceRows.length&&!pieceRows.some(p=>p.pieces||p.rate||p.name.trim())){pieceRows=w.pieceRows.map(p=>({name:p.name,pieces:undefined,rate:p.ratePaise?rateRupees(p.ratePaise):undefined}));auto.rows=true}
 }
 function unfill(){
  if(auto.rate!==undefined&&workIn.ratePaise===auto.rate)workIn.ratePaise=undefined;
  if(auto.name&&workName===auto.name)workName='';
  if(auto.rows&&!pieceRows.some(p=>p.pieces))pieceRows=[];
  auto={};
 }
 // Picking the employee on a new work picks their template, as set on the employee: among those linked to them, the one of their latest
 // work, else the first; with none linked, their latest work's template (or the company's only one). Its last figures fill in.
 function pickEmployee(id:string){
  // Picked before the last figures are in: they are filled in as they come (openWork).
  if(kind!=='works'||start.id||openLate)return;
  unfill();
  const employee=customers.find(c=>c.id===id);if(!employee)return;
  const all=company.workTemplates??[],own=(employee.templateIds??[]).map(id=>all.find(t=>t.id===id)).filter((t):t is WorkTemplate=>!!t),pool=own.length?own:all;
  const last=works?.latest(id,pool);
  const t=pool.find(x=>x.id===last)??(own.length?own[0]:pool.length===1?pool[0]:undefined);
  if(t)pickTemplate(t,id);else if(!workName.trim())workName=all.find(x=>x.id===templateId)?.name??'';
 }
 // A work's link to a product's process: picking the process starts it (in process); ticking Finished finishes it. markDone starts as
 // whether this work finished it, so a new work leaves it unticked.
 // Return on a grouped works row opens a new work with the group's process (?process, ?product) and template (?template).
 let processId=$state(start.processId||(!start.id&&route.query.get('process'))||'');let processProduct=$state(start.processProductId||(!start.id&&route.query.get('product'))||'');
 // stepOf: a step of the product the work is on (works), once the product's steps are here.
 $effect(()=>{const id=processProduct;untrack(()=>works?.on(id))});
 const employeeName=(id:string)=>records.find(x=>x.kind==='employees'&&x.id===id)?.name??'';
 const stepOf=(product:string,step:string)=>works?.stepsOf(product)?.product.processes?.find(p=>p.id===step);
 // finishedIt is undefined when only the step could tell and its product cannot be read, as by a member whose role holds works but not
 // products: the save then says nothing of the step, which stays as it is. A new work and an unfinished one have finished no step.
 const finishedIt=()=>{const step=stepOf(start.processProductId??'',start.processId??'');return step?step.workId===start.id:start.id&&!start.open?undefined:false};
 let finished=untrack(finishedIt),markDone=$state(!!finished);
 // openLate: the form is open before its employees, the last figures and the steps of its product are in (worksIn). Whether the work finished
 // its step, and what a new work opens with (openWork), are then set as they come, before the step's own rates below; nothing is saved
 // before that (save).
 const firstProduct=untrack(()=>processProduct);let worksIn=$derived(listsIn&&(!works||works.has(firstProduct)));
 const newWork=untrack(()=>kind==='works'&&!start.id);let openLate=untrack(()=>kind==='works'&&!worksIn);const firstType=untrack(()=>workType);
 // Picking a step on a new work takes the step's work template (when it has one) and fills the work's rates from the employee's rates set on
 // the process, in the template's unit: the rate a gram, and each row's rate a piece. Once a step; an edit keeps what was saved.
 let filledFor='';
 $effect(()=>{const id=processId,step=stepOf(processProduct,id);if(kind!=='works'||!worksIn)return;
  untrack(()=>{
   // What was chosen or typed while they were on their way stays.
   const kept=openLate?{template:chosenByHand(),rate:workIn.ratePaise!==undefined,rows:pieceRows.some(r=>r.rate!==undefined)}:undefined;
   if(openLate){openLate=false;if(start.id)markDone=!!(finished=finishedIt());else openWork()}
   if(start.id||!step||filledFor===id)return;filledFor=id;fillStep(step,kept)})});
 function fillStep(step:Process,kept?:{template:boolean;rate:boolean;rows:boolean}){
  const t=(company.workTemplates??[]).find(x=>x.id===step.templateId);if(t&&t.id!==templateId&&!kept?.template)pickTemplate(t);
  const b=rateBasis(company,step),gram=rateRupees(step.employeeRatePaise,step.employeeRateMilli),piece=rateRupees(step.employeePieceRatePaise,step.employeePieceRateMilli);
  if(b.grams&&gram&&!kept?.rate)workIn.ratePaise=gram;
  if(b.pieces&&piece&&!kept?.rows){if(!pieceRows.length)pieceRows.push({name:'',pieces:undefined,rate:undefined});for(const r of pieceRows)r.rate=piece}
 }
 // What this work did, that a step's rates are per, for the customer's side of its profit (see ProcessLink).
 let workDid=$derived({mg:workType==='diff'?workOut?.weightMg??0:workOut?.netMg??0,pcs:hasPieces(workType)?pieceOut().reduce((s,p)=>s+p.pieces,0):0});
 // The work's own prices for its step's customer (see ProcessPrices): asked on saving a work on a step a customer pays for. ownNow: what they
 // come to as the form stands, for the step's figures above (undefined: the process's rate charges it). The form holds the rates in rupees,
 // as the window's boxes do; procPrices are they as the work keeps them, with their thousandths of a rupee for a third decimal.
 let procOwn=$state(!!start.processOwn);let procPrice=$state.raw<WorkPrices>({gramRate:rateRupees(start.processGramRatePaise,start.processGramRateMilli)||undefined,pieces:start.processPieces??0,pieceRate:rateRupees(start.processPieceRatePaise,start.processPieceRateMilli)||undefined});
 const procPrices=()=>{const g=rateSplit(procPrice.gramRate),p=rateSplit(procPrice.pieceRate);return {processOwn:procOwn,processGramRatePaise:g.paise,processGramRateMilli:g.milli,processPieces:procPrice.pieces,processPieceRatePaise:p.paise,processPieceRateMilli:p.milli}};
 let ownNow=$derived(kind==='works'&&procOwn?ownPaise({type:workType,netMg:workOut?.netMg??0,weightMg:workOut?.weightMg??0,pieceRows:hasPieces(workType)?pieceOut():[],...procPrices()}):undefined);
 let priceAsk=$state<{step:Process;product:ERPRecord;customerName:string;last:Record<string,number>;carried:boolean;rows:WorkPiece[];mg:number;amountPaise:number;done:(c:PriceChoice|null)=>void}|null>(null);
 // Saving a work on a step a customer pays for asks how they pay for it (ProcessPrices): at the process's rate, or each entry at a price of its
 // own (pieces × ₹ a piece per row, net weight × ₹ a gram). Closing the window leaves the work unsaved. A work with nothing to price yet (no
 // piece rows, no net weight) keeps what it had; one on the company's own step or on none has no prices of its own.
 function askPrices(r:ERPRecord):Promise<boolean>{
  const told=works?.stepsOf(r.processProductId??''),product=told?.product,step=product?.processes?.find(p=>p.id===r.processId);
  const payer=step?step.customerId||product?.customerId||'':'';
  const keep=()=>{Object.assign(r,procPrices())};
  // A step that is not here to read, as for a role without products, says nothing of who pays: the work keeps the prices it had, and the
  // API drops them where no customer pays.
  if(r.processId&&!step){keep();return Promise.resolve(true)}
  if(!product||!step||!payer||payer===selfCustomer){r.processOwn=false;return Promise.resolve(true)}
  const rows=r.pieceRows??[],mg=workUnits(r).mg;
  if(!rows.length&&!mg){keep();return Promise.resolve(true)}
  return new Promise(resolve=>{priceAsk={step,product,customerName:told?.customers[payer]??'',last:told?.prices[payer]??{},carried:!!told?.works[step.id]?.carried,rows,mg,amountPaise:workOut?.amountPaise??0,done:c=>{
   priceAsk=null;if(!c){resolve(false);return}
   procOwn=c.own;procPrice={gramRate:c.gramRate,pieces:c.pieces,pieceRate:c.pieceRate};
   if(hasPieces(workType))liveRows().forEach((p,i)=>{p.cRate=c.rowRates[i]||undefined});
   keep();r.pieceRows=rows.map((p,i)=>{const s=rateSplit(c.rowRates[i]);return {...p,customerRatePaise:s.paise,customerRateMilli:s.milli}});resolve(true)}}});
 }
 // "Add work" on an employee's page opens with the employee named, so their template is picked at once. Of a template or type chosen before
 // the lists were in, only the last figures are still to be filled in.
 const chosenByHand=()=>!!templateId||workType!==firstType;
 function openWork(){
  if(chosenByHand()){if(templateId)fillFrom(lastOf(templateId,customerId));return}
  if(customerId)pickEmployee(customerId);
  const t=(company.workTemplates??[]).find(x=>x.id===route.query.get('template'));if(t)pickTemplate(t);
 }
 if(newWork&&!openLate)untrack(openWork);
 // The figures a new work is filled in with, to see whether they changed while saving waited for the lists.
 const filled=()=>JSON.stringify([templateId,workType,workName,workIn,pieceRows]);
 // Suggestions from earlier entries, newest first and this party's own first: rates of the same template (or type) and piece rates on work
 // and names for its rows, which the server reads for the form (works), and a bill line's rate for the same product and kind of rate.
 const firstFew=<T,>(values:T[],n=8)=>[...new Set(values)].slice(0,n);
 $effect(()=>{const id=customerId;untrack(()=>works?.by(id))});
 let workRates=$derived(works?.rates(templateId||workType)??[]);
 let pieceRates=$derived(works?.pieceRates??[]);
 // The rates offered for this work, a tap each: the employee's own on this template (or type), newest first, then what others are paid
 // on it, the most usual first.
 let rateTips=$derived(works?.tips(templateId||workType)??[]);
 // A piece row's rate, filled in once its name is typed: what this employee was last paid for a piece of that name, else anyone.
 const pieceRateFor=(name:string)=>works?.pieceRate(name);
 let workNames=$derived(works?.names??[]);
 let lineRates=$derived.by(()=>{const type=entry==='retail'?'retail':entry==='tax'?'qty':lineRateType;return isDocument&&lineProduct?firstFew(lastRates(lineProduct,type).map(p=>type==='weight'?rateToUnit(p,wUnit):rateRupees(p))):[]});
 // Employees: the templates they work on; their work offers only these (none ticked: all).
 let employeeTpl=$state<string[]>([...(start.templateIds??[])]);
 // Employees: an affiliate partner (handled as an employee, tagged Affiliate) earns commission on the bills and works that name them: a
 // percent of a bill by default, and per work template a percent of the work's amount or a fixed amount. Inputs show % and ₹.
 let empType=$state<''|'affiliate'|'self'>(start.employeeType??'');
 let affInvoice=$state<number|undefined>(start.affInvoiceBps?start.affInvoiceBps/100:undefined);
 // The company's templates when the form opened (it opens afresh each time).
 let affWork=$state((()=>(company.workTemplates??[]).map(t=>{const rule=start.affWorks?.find(x=>x.templateId===t.id);return {templateId:t.id,name:t.name,mode:(rule?.mode??'pct') as 'pct'|'amt',value:rule?rule.value/100:undefined as number|undefined}}))());
 // A sales bill or a work names the partner who brought it (optional); the API works out the commission and makes it the partner's own
 // work entry. A bill's percent starts at the partner's default; a work's commission is the partner's rule for its template.
 let partners=$derived(records.filter(x=>isAffiliate(x)&&(inMetal(x,recordMetal)||x.id===start.affiliateId)));
 let affiliateId=$state(start.affiliateId??'');let affiliatePct=$state<number|undefined>(start.affiliateBps?start.affiliateBps/100:undefined);
 let partner=$derived(partners.find(x=>x.id===affiliateId));
 function pickPartner(id:string){const p=partners.find(x=>x.id===id);if(p?.affInvoiceBps)affiliatePct=p.affInvoiceBps/100}
 // Sales bills earn it (a sales return takes it back); purchases do not. Before tax, after the discount, as the API works it out.
 let earnsOnBill=$derived(kind==='retail'||((kind==='invoices'||kind==='estimates')&&['sales','retail','sales_return'].includes(invType)));
 let billCommission=$derived(partner&&earnsOnBill?Math.round((subtotal-discountPaise)*Math.round((affiliatePct||0)*100)/10000):0);
 let workRule=$derived(kind==='works'&&partner?partner.affWorks?.find(x=>x.templateId===templateId):undefined);
 let workCommission=$derived(!workRule?0:workRule.mode==='amt'?workRule.value:Math.round((workOut?.amountPaise??0)*workRule.value/10000));
 // A work payment: money, and a weight that is worth its rate a gram (added to the amount), fine that comes off the employee's weight
 // balance, or both. amountPaise holds the money and the weight's worth (cutPaise) together.
 let wageAmount=$state<number|undefined>(start.amountPaise-(start.cutPaise||0)?(start.amountPaise-(start.cutPaise||0))/100:undefined);
 let wageGiven=$state<number|undefined>(wageWeight(start)?toUnit(wageWeight(start),wUnit):undefined);
 let wageRate=$state<number|undefined>(start.ratePaise?start.ratePaise/100:undefined);
 let wageIsFine=$state(!!start.fineMg||!start.cutPaise);
 // Same signs as the API: work adds to what you owe the employee (negative), a payment takes off it.
 // Weight: a diff work adds weight − return (receivable), and a payment removes it from the employee's weight.
 let wageMg=$derived(fromUnit(wageGiven,wUnit));
 let wageWorth=$derived(wageMg>0?Math.round(wageMg*Math.round((wageRate||0)*100)/1000):0);
 let wageFineMg=$derived(wageIsFine&&!imit?roundFine(wageMg,fineStep(recordMetal)):0);
 let afterWork=$derived(kind==='wages'?basePaise+Math.round((wageAmount||0)*100)+wageWorth:basePaise-(workOut?.amountPaise??0));
 let afterEmpFine=$derived(kind==='wages'?baseFine-wageFineMg:baseFine+(workType==='diff'?(workOut?.fineMg??0):0));
 let showEmpWeight=$derived(!imit&&!!customer&&(!!baseFine||afterEmpFine!==baseFine||!!fineOf(customer,recordMetal,true)||(kind==='works'&&workType==='diff')||(kind==='wages'&&(customer.templateIds?.length?customer.templateIds.some(id=>company.workTemplates?.find(t=>t.id===id)?.type==='diff'):(company.workTemplates??[]).some(t=>t.type==='diff')))));
 let rackNames=$derived.by(()=>{const from=Math.round(rackFrom||0),to=Math.round(rackTo||0);if(from<0||to<from||to-from>=100)return [];const width=String(to).length;return Array.from({length:to-from+1},(_,i)=>`${rackPrefix.trim()}${String(from+i).padStart(width,'0')}`)});
 let rackTotal=$derived(counts.weight?rackRows.reduce((s,x)=>s+fromUnit(x.weight,wUnit),0):0);let rackPieces=$derived(counts.pieces?rackRows.reduce((s,x)=>s+Math.round(x.pieces||0),0):0);
 // The Group wise tab edits the same rows as Single, under each product's range groups. Only the open tab's
 // inputs exist, so a hidden tab's invalid weight cannot silently block saving.
 let rackView=$state('single');
 let rackByGroup=$derived(byRangeGroup(rackRows.filter(x=>x.productId&&x.touch),x=>Math.round((x.touch||0)*100),company,recordMetal));
 function refreshProductLabels(pid:string,force=false){if(!pid||(!force&&pid in labelSummaries))return;api<{data:ProductLabelSummary}>(`/labels/summary?productId=${encodeURIComponent(pid)}`).then(res=>{labelSummaries[pid]=res.data??{productId:pid,total:{pieces:0,netMg:0},ranges:{}}}).catch(()=>{})}
 $effect(()=>{const pid=lineProduct;if((kind==='invoices'||kind==='retail')&&!stockIn&&pid){refreshProductLabels(pid)}});
 let prodLabelSum=$derived(product?labelSummaries[product.id]:undefined);
 let hasSavedBarcodes=$derived((prodLabelSum?.total.pieces??0)>0);
 let rangeStockOptions=$derived.by(()=>{if(!product||!prodLabelSum)return[];const rt=rangeTypeOf(product),counts=prodLabelSum.ranges??{};const out:{id:string;label:string;pieces:number;netMg:number}[]=[];for(const wr of product.weightRanges??[]){const c=counts[wr.id];if(c?.pieces>0)out.push({id:wr.id,label:weightRangeText(wr,rt),pieces:c.pieces,netMg:c.netMg})}if((counts._other?.pieces??0)>0)out.push({id:'_other',label:'Other weights',pieces:counts._other.pieces,netMg:counts._other.netMg});return out});
 let suggestedRange=$derived(product&&hasSavedBarcodes&&!lineTag&&!lineTags.length&&(draft?.netWeightMg??0)>0?matchWeightRange(product,draft!.netWeightMg):undefined);
 async function loadRangeLabels(rid:string){if(!product)return;rangeLabelsBusy=true;selectedRangeLabelIds=[];try{const res=await api<{data:ProductLabel[]}>(`/labels?productId=${encodeURIComponent(product.id)}&rangeId=${encodeURIComponent(rid||'_all')}&limit=200`);rangeLabels=res.data??[]}catch{rangeLabels=[]}finally{rangeLabelsBusy=false}}
 async function removeLabelsNow(ids?:string[]){if(!product)return;try{const body=ids?.length?{productId:product.id,ids}:{productId:product.id,rangeId:lineRemoveRangeId||'_all',count:lineRemoveCount};const res=await api<{message:string}>('/labels/remove','POST',body);toast.success(res.message);if(!ids?.length){lineRemoveCount=0;lineRemoveRangeId=''}else{selectedRangeLabelIds=selectedRangeLabelIds.filter(id=>!ids.includes(id))}refreshProductLabels(product.id,true);if(rangeListOpen)await loadRangeLabels(lineRemoveRangeId)}catch(e){toast.error((e as Error).message)}}
 function useSavedLabelOnLine(lbl:ProductLabel){if(!product)return;const u=entry==='full'?wUnit:'g';const g=lbl.grossMg||(lbl.netMg+(lbl.bagMg??0)),b=lbl.bagMg??0;if(!lineTag&&!lineTags.length&&!lineWeight){lineWeight=entry==='full'?toUnit(g,wUnit):g/1000;if(b>0){bagRows=[bagRow(1,entry==='full'?toUnit(b,u):b/1000)];bagsOpen=true}if(lbl.touchBps&&!imit){lineTouch=lbl.touchBps/100;if(!stockIn&&entry!=='tax')lineStockTouch=lineTouch}}if(!lineTag&&!lineTags.length)lineTag=lbl.tag;else if(lineTag!==lbl.tag&&!lineTags.includes(lbl.tag))lineTags=[...lineTags,lbl.tag];lineRemoveRangeId='';lineRemoveCount=0;toast.success(`Selected label ${lbl.tag}`)}
 // The rack a picked product comes off: one chosen before the product stays if it holds the product, else the product's first purity
 // takes the rack holding most of it.
 function pickPlace(){if(!stockIn&&lineProduct&&lineRack&&!racks.find(r=>r.id===lineRack)?.rackItems.some(i=>i.productId===lineProduct&&(i.weightMg>0||(i.pieces??0)>0))){lineRack='';rackAuto=false}pickTouch(touchPicks[0])}
 // A product found in a long list comes before the racks that hold it (BillLists). They follow in a moment, and the line then takes
 // its rack as it would have at once; what was typed or chosen meanwhile stays. addLine waits for this.
 let placing:Promise<void>|undefined;
 function placeLater(){
  const id=lineProduct,now=()=>[lineTouch,lineStockTouch,lineRack,rackPicks].join(),was=now(),picks=rackPicks;
  const run:Promise<void>=placing=lists!.stock([id]).then(()=>{
   if(lineProduct!==id)return;
   if(now()===was)pickPlace();
   else if(takesRack&&!lineRack&&rackPicks===picks){lineRack=heaviestRack(lineStock)?.id||'';rackAuto=!!lineRack}
  }).catch(()=>{/* the line names no rack, and the API takes it off the racks that hold the product */}).finally(()=>{if(placing===run)placing=undefined});
 }
 // Purchases use the product's purchase wastage and rate; sales and sales returns its sale ones. Its HSN and GST fill a With Tax line.
 function pickProduct(){lineDescription='';lineTags=[];lineRemoveRangeId='';lineRemoveCount=0;rangeListOpen=false;rangeLabels=[];removeBarcodesOpen=false;selectedRangeLabelIds=[];if(lists&&!lists.knows([lineProduct])){pickTouch(touchPicks[0]);placeLater()}else pickPlace();const buying=invType.startsWith('purchase');lineWastage=product?(buying?product.purchaseWastageBps:product.saleWastageBps)/100:undefined;
  if(product&&entry==='tax'){lineHsn=product.hsn;lineGst=product.taxBps/100;lineRate=(buying?product.purchaseRatePaise:product.saleRatePaise)/100||undefined}
  else if(product)fillRate();
  if(product&&isRetail)lineFineRate??=product.saleRatePaise/100||undefined;
  // A retail line starts at the product's retail price (Products → Retail price) where it has one.
  lineVariant='';lineRetailUnit='';if(product&&entry==='retail'&&product.retail){const p=product.retail;if(p.wastageBps)lineWastage=p.wastageBps/100;lineRetailUnit=p.unit||'';if(p.ratePaise||p.rateMilli)lineRate=rateRupees(p.ratePaise,p.rateMilli)}
  if(product)setTimeout(()=>weightEl?.focus())}
 // A retail variant fills its wastage, rate and way, and its weight when it names one.
 function pickVariant(id:string){lineVariant=id;const v=product?.retail?.variants.find(x=>x.id===id);if(!v)return;lineWastage=v.wastageBps/100;lineRetailUnit=v.unit||'';lineRate=rateRupees(v.ratePaise,v.rateMilli)||undefined;if(v.weightMg)lineWeight=v.weightMg/1000}
 // A weight or piece line (and a retail line's labour) fills its rate when the product is picked: the rate this party was last billed for
 // it (recent puts their bills first), else anyone's last, else the product's own sale or purchase rate, which is a gram's and so ×1000
 // on a weight line's ₹ per kg. A piece rate has no product rate to fall back on.
 function fillRate(){if(!product)return;const rt=entry==='retail'?'retail':lineRateType,own=invType.startsWith('purchase')?product.purchaseRatePaise:product.saleRatePaise;
  const paise=lastRate(product.id,rt)||(rt==='weight'?own*1000:0);lineRate=(rt==='weight'?rateToUnit(paise,wUnit):rateRupees(paise))||undefined}
 function typeProduct(text:string,fromBlur=false){lineProduct='';lineDescription=titleWords(text);formError='';if(!fromBlur)setTimeout(()=>{weightEl?.focus();weightEl?.select()})}
 // A scan fills the line entry, or waits while another line is being entered.
 function loadScan(s:Scan){lineTag=s.tag??'';lineTags=[];lineRemoveRangeId='';lineRemoveCount=0;rangeListOpen=false;lineRack=s.rackId||nextRack;rackAuto=false;lineProduct=s.productId;pickProduct();if(s.touchBps&&!imit){lineTouch=s.touchBps/100;if(!stockIn&&entry!=='tax')lineStockTouch=lineTouch}
  // A product's label brings its gross, bag and net weight (a weighed piece) or its pieces (a box of 12): the line takes them.
  const u=entry==='full'?wUnit:'g';
  const gross=s.grossMg||(s.bagMg&&s.weightMg?s.weightMg+s.bagMg:s.weightMg||0),bag=s.bagMg||0;
  if(gross&&!byPiece)lineWeight=entry==='full'?toUnit(gross,wUnit):gross/1000;
  if(bag>0&&!imit&&!byPiece){bagRows=[bagRow(1,entry==='full'?toUnit(bag,wUnit):bag/1000)];bagsOpen=true}
  if(s.tag&&!s.grossMg&&!s.bagMg&&!byPiece){
   void api<{data:ProductLabel[]}>(`/labels?productId=${encodeURIComponent(s.productId)}&tag=${encodeURIComponent(s.tag)}&limit=1`).then(res=>{
    const lbl=res.data?.[0];if(!lbl||lineProduct!==s.productId||lineTag!==s.tag)return;
    const g=lbl.grossMg||(lbl.netMg+(lbl.bagMg??0)),b=lbl.bagMg??0;
    if(g>0)lineWeight=entry==='full'?toUnit(g,wUnit):g/1000;
    if(b>0&&!imit){bagRows=[bagRow(1,entry==='full'?toUnit(b,u):b/1000)];bagsOpen=true}
   }).catch(()=>{});
  }
  if(s.pieces){linePieces=s.pieces;if(!imit&&entry==='full'&&!s.weightMg&&!s.grossMg){lineRateType='piece';fillRate()}}}
 // A code typed by a barcode scanner into the product box, then Enter: a label's (its code with *T, *G, *B, *W or *Q parts) fills the line
 // as a scan does, and a product's or a box's own code picks it, before the text could be taken as a product's typed name. Where the
 // products are a long list, a text that can be a code (no space, a digit in it) is looked for on the server first.
 function takeCode(hit:ReturnType<typeof findLabel>){
  const r=hit?.record;if(!hit||!r||(r.kind==='products'?r.metal!==recordMetal:!boxes.some(b=>b.id===r.id)))return false;
  if(r.kind==='products'&&(hit.touchBps||hit.grossMg||hit.bagMg||hit.weightMg||hit.pieces||hit.rangeId))onscan({productId:r.id,rackId:'',touchBps:hit.touchBps,grossMg:hit.grossMg||undefined,bagMg:hit.bagMg||undefined,weightMg:hit.weightMg||undefined,pieces:hit.pieces||undefined,tag:hit.tag||undefined,rangeId:hit.rangeId||undefined});
  else{lineProduct=r.kind==='products'?r.id:`box:${r.id}`;pickLine()}
  return true}
 function labelTyped(text:string){
  if(takeCode(findLabel(text,[...metalProducts,...boxes])))return true;
  if(!lists||lists.whole('products')||/\s/.test(text)||!/\d/.test(text))return false;
  inTurn(async()=>{if(!takeCode(await lists.label(text)))typeProduct(text)});
  return true}
 // A box sells whole: scanning or picking it on a bill that takes stock out adds every line it holds, each taken off the box, at the product's
 // sale wastage and the rate last billed for that product (its sale rate on With Tax lines). Lines of a precious metal's box counted in pieces
 // alone wait in the scan queue for their weight. The API removes the box once a bill sells everything in it.
 let sellsBox=$derived(isDocument&&!stockIn);
 let boxes=$derived(sellsBox?racks.filter(r=>r.box&&r.rackItems.length):[]);
 let boxOptions=$derived(boxes.map(b=>({value:`box:${b.id}`,label:`${b.name} · box`,hint:`${b.code} · ${b.rackItems.length} line${b.rackItems.length===1?'':'s'} · ${qtyLabel(b.weightMg,piecesOf(b.rackItems))}`,text:`${b.name} ${b.code} ${b.qrCode} box`,exact:[b.qrCode,b.code]})));
 let boxNote=$state('');
 const lastRate=(productId:string,rateType:string)=>lastRates(productId,rateType)[0]??0;
 // The rates of a line that a box or a label brings: the product's own with GST, else the last one billed, and the fine rate typed above,
 // each whole to its third decimal as on a line that is typed.
 const broughtRates=(p:ERPRecord,rateType:string)=>{const r=rateSplit((entry==='tax'?p.saleRatePaise:lastRate(p.id,rateType))/100),f=rateSplit(entry==='retail'?lineFineRate:0);
  return {ratePaise:r.paise,...(r.milli?{rateMilli:r.milli}:{}),fineRatePaise:f.paise,...(f.milli?{fineRateMilli:f.milli}:{})}};
 function addBox(box:ERPRecord){
  formError='';
  if(lines.some(l=>l.rackId===box.id)){formError=`Box ${box.name} is already on this bill.`;return}
  if(isRetail&&!imit&&!(lineFineRate||0)){formError='Enter the current fine rate per gram first: box lines are priced with it.';return}
  let added=0,waiting=0;
  for(const i of box.rackItems){const p=products.find(x=>x.id===i.productId);if(!p)continue;const pieces=i.pieces??0;
   if(!imit&&i.weightMg<1){scanQueue.push({productId:p.id,rackId:box.id,touchBps:i.touchBps});waiting++;continue}
   const rateType=entry==='retail'?'retail':entry==='tax'?'qty':imit&&!i.weightMg?'piece':'weight';
   lines.push(priceLine(p,{rackId:box.id,rackName:box.name,touchBps:i.touchBps,stockTouchBps:0,weightMg:i.weightMg,bags:[],wastageBps:entry==='tax'||imit?0:p.saleWastageBps,rateType,pieces,...broughtRates(p,rateType),hsn:entry==='tax'?p.hsn:'',taxBps:entry==='tax'?p.taxBps:0}));added++}
  boxNote=`Box ${box.name}: ${added} line${added===1?'':'s'} added${waiting?`, ${waiting} waiting for a weight below`:''}. Check the rates, then save; the box goes once sold.`;
  if(waiting&&!lineProduct){const next=scanQueue.shift();if(next)loadScan(next)}
 }
 function pickLine(){countPick(company.id,lineProduct);if(lineProduct.startsWith('box:')){const box=boxes.find(b=>`box:${b.id}`===lineProduct);lineProduct='';if(box)onscan({productId:'',rackId:box.id,touchBps:0});return}pickProduct()}
 // Scans are taken in the order they come. What one names may still have to be read (BillLists): it waits for that, and so do the
 // scans after it.
 let turns:Promise<void>|undefined;
 function inTurn(run:()=>unknown){const next:Promise<void>=turns=(turns??Promise.resolve()).then(run).then(()=>{},e=>{formError=(e as Error).message}).finally(()=>{if(turns===next)turns=undefined})}
 function onscan(s:Scan){
  if(!lists||(!turns&&lists.knows([s.productId])&&(s.productId||(lists.whole('racks')&&lists.whole('products'))))){takeScan(s);return}
  inTurn(async()=>{
   if(s.productId)await lists.stock([s.productId]);
   // A rack is known by its name; a box needs everything in it too.
   else{await lists.ready('racks');if(racks.find(r=>r.id===s.rackId)?.box)await lists.contents(s.rackId)}
   takeScan(s)});
 }
 function takeScan(s:Scan){
  if(!s.productId&&sellsBox){const box=boxes.find(b=>b.id===s.rackId);if(box){addBox(box);return}}
  if(!s.productId){nextRack=s.rackId;lineRack=s.rackId;rackAuto=false;formError='';return}
  const p=products.find(x=>x.id===s.productId);
  if(!p||p.metal!==recordMetal){formError=p?`${p.name} is ${p.metal}; this ${kindLabels[kind].one.toLowerCase()} is ${recordMetal}.`:'The scanned product is not available.';return}
  // Weight range barcode: fetch every active generated label in that weight range and add them all at once.
  if(s.rangeId){
   formError='';
   void api<{data:ProductLabel[]}>(`/labels?productId=${encodeURIComponent(p.id)}&rangeId=${encodeURIComponent(s.rangeId)}&limit=500`).then(res=>{
    const items=(res.data??[]).filter(l=>l.tag&&lineTag!==l.tag&&!lines.some(x=>x.tag===l.tag)&&!scanQueue.some(q=>q.tag===l.tag));
    if(!items.length){toast.info(`No active pieces in that weight range of ${p.name}`);return}
    for(const l of items){
     const touch=l.touchBps||s.touchBps||((p.stocks.find(x=>!x.unfinished)??p.stocks[0])?.touchBps??0);
     if(imit||touch>0){
      const rateType=entry==='retail'?'retail':entry==='tax'?'qty':'weight';
      lines.push({...priceLine(p,{rackId:s.rackId||nextRack,touchBps:imit?0:touch,stockTouchBps:imit?0:touch,weightMg:l.netMg,bags:[],wastageBps:entry==='tax'||imit?0:p.saleWastageBps,rateType,pieces:1,...broughtRates(p,rateType),hsn:entry==='tax'?p.hsn:'',taxBps:entry==='tax'?p.taxBps:0}),tag:l.tag});
     }else{
      scanQueue.push({productId:p.id,rackId:s.rackId||'',touchBps:s.touchBps,weightMg:l.netMg,pieces:1,tag:l.tag});
     }
    }
    if(scanQueue.length&&!lineProduct){const next=scanQueue.shift();if(next)loadScan(next)}
    toast.success(`Added ${items.length} piece${items.length===1?'':'s'} from weight range`);
   }).catch(e=>toast.error((e as Error).message));
   return;
  }
  // One label goes on a bill once: its ID (*N) on a line, waiting, or in the line entry is a second scan of the same piece.
  if(s.tag&&(lineTag===s.tag||lines.some(l=>l.tag===s.tag)||scanQueue.some(q=>q.tag===s.tag))){formError=`Label ${s.tag} of ${p.name} is on this ${kindLabels[kind].one.toLowerCase()} already.`;toast.error(formError,{id:'label-twice'});return}
  if(!s.tag&&s.weightMg&&lines.some(l=>l.productId===s.productId&&l.netWeightMg===s.weightMg&&(!s.touchBps||l.touchBps===s.touchBps)))toast.warning(`A ${p.name} of the same weight is on this bill already. Check it is another piece.`,{id:'label-same'});
  formError='';
  // The next label scanned adds the line the last one filled (its weight and touch came with it), so pieces go on scan after scan;
  // a line that still needs something typed (a rate) stays, and the new label waits.
  if(lineProduct&&lineTag&&editIndex<0)addLine();
  if(lineProduct)scanQueue.push(s);else loadScan(s);
 }
 // What the camera reads, looked for here: a rack comes with everything on it, as its lines are then picked from.
 let scannable=$derived(lists?[...lists.products,...lists.racks]:records);
 const readCode=lists?async(code:string)=>{const hit=await lists.label(code);if(hit?.record.kind!=='racks')return hit;const rack=await lists.contents(hit.record.id);return rack&&{...hit,record:rack}}:undefined;
 // The same for a work, whose rows take a product or a box: from the camera both are read already, a paired phone only names them.
 const bringScan=async(s:Scan)=>{if(s.productId)await lists?.fetch('products',[s.productId]);else await lists?.contents(s.rackId)};
 const focusField=(selector:string)=>{const el=formEl?.querySelector<HTMLElement>(selector);el?.focus();if(el instanceof HTMLInputElement)el.select()};
 // Shortcuts: Alt+S or Ctrl+Enter saves; F2 product, F4 party, F8 phone scanning; Alt+L or Alt+A adds the line, Alt+D removes the
 // line being edited (else the last), Alt+N clears the line entry for a new line, Alt+C (retail) turns a price at touch + wastage into the fine rate; work: Alt+A adds a row, Alt+D removes the last;
 // payments: Alt+1, 2, 3 add a cash, fine or fine cut row; payments and metal stock: Alt+Shift+R switches direction (Alt+R alone opens the MCX rates, App.svelte).
 // Minimal screens: a bill or payment shows what every one needs; the rest shows when its shortcut is pressed (or its chip
 // clicked), and stays shown or hidden on this device for this kind of record. Hidden parts stay in the form, so what
 // they hold is saved all the same. Notes already written show on their own.
 type Extra='customer'|'notes'|'balance'|'scan'|'rate'|'rack';
 const extraList:[Extra,string,string][]=[['customer','KeyC','Customer details'],['notes','KeyD','Notes'],['balance','KeyB','Balance before and after'],['scan','KeyH','Scan by phone or camera'],['rate','KeyT','Rate by'],['rack','KeyK','Take from rack']];
 let extrasKey=$derived(`annex-extras-${kind}`);
 let extras=$state<Record<Extra,boolean>>((()=>{let x:Partial<Record<Extra,boolean>>={};try{x=JSON.parse(localStorage.getItem(extrasKey)??'{}')}catch{/* nothing kept */}
  return {customer:!!x.customer,notes:!!x.notes||!!start.notes,balance:!!x.balance,scan:!!x.scan,rate:!!x.rate,rack:!!x.rack}})());
 const keepExtras=()=>{try{localStorage.setItem(extrasKey,JSON.stringify(extras))}catch{/* private mode */}};
 function toggleExtra(x:Extra|'all'){if(x==='all'){const on=!extraList.every(([k])=>extras[k]);for(const [k] of extraList)extras[k]=on}else extras[x]=!extras[x];keepExtras()}
 let extrasHere=$derived(isDocument||kind==='payments');
 let shortcutsOpen=$state(false);
 // This page's shortcuts, for its dialog (? or the keyboard button in the bar): what each key does on this form.
 let pageKeys=$derived<[string,string][]>([
  ...(isDocument?[['F2','Product search'],['F4','Customer or supplier'],['Enter','Add the line'],['Alt+L','Add the line'],['Alt+D','Remove the line being edited (else the last)'],['Alt+N','Clear the line entry for a new line'],['Shift+Enter / Alt+U','A product not in your list'],['F8','Scan with phone'],['F9 / Alt+W','Scale weight'],['F10','Scale settings']] as [string,string][]:[]),
  ...(kind==='invoices'&&!imit?[['Alt+F','Customer fine and its past changes']] as [string,string][]:[]),
  ...(entry==='retail'?[['Alt+C','Price at purity + wastage into the fine rate']] as [string,string][]:[]),
  ...(kind==='payments'?[['F4','Customer or vendor'],['Alt+1','Cash row'],...(imit?[]:[['Alt+2','Fine row'],['Alt+3','Fine cut row'],['Alt+F','Customer fine and its past changes']]),['Alt+Shift+R','Received or paid'],...(canLiveRate(store?.user)?[['Alt+R','Live rates']]:[])] as [string,string][]:[]),
  ...(kind==='works'?[['Alt+A','Add a row'],['Alt+D','Remove the last row']] as [string,string][]:[]),
  ...(kind==='payments'||kind==='works'||kind==='racks'||kind==='products'||kind==='commodities'?[['F9 / Alt+W','Scale weight'],['F10','Scale settings']] as [string,string][]:[]),
  ...(extrasHere?[...extraList.map(([,code,label])=>[`Alt+Shift+${code.slice(3)}`,`Show or hide: ${label}`] as [string,string]),['Alt+Shift+A','Show or hide every extra field']] as [string,string][]:[]),
  ['Alt+S / Ctrl+Enter','Save'],['?','This list'],
 ]);
 function keys(e:KeyboardEvent){
  if((e.ctrlKey||e.metaKey)&&e.key==='Enter'){e.preventDefault();formEl?.requestSubmit();return}
  const hit=(test:boolean,run:()=>void)=>{if(!test)return false;e.preventDefault();run();return true};
  if(e.key==='F2'&&hit(isDocument,()=>focusField('input[aria-label="Product"]')))return;
  if(e.key==='F4'&&hit(isDocument||kind==='payments',()=>focusField('input[aria-label="Customer"],input[aria-label="Supplier"],input[aria-label="Vendor"]')))return;
  if(e.key==='F8'&&hit(isDocument,()=>{extras.scan=true;pairing=!pairing}))return;
  if(e.key==='F9'&&hit(hasScaleBar,()=>weightCheckOpen?fetchPortTotalWeight():applyScaleWeight()))return;
  // ? on a form (not while typing) lists this form's shortcuts, before the app's own list.
  if(e.key==='?'&&!e.altKey&&!e.ctrlKey&&!e.metaKey&&!(e.target as HTMLElement).closest?.('input,textarea,select,[contenteditable]')){e.preventDefault();e.stopImmediatePropagation();shortcutsOpen=true;return}
  if(!e.altKey||e.ctrlKey||e.metaKey)return;
  // Alt+Shift+letter shows or hides one extra part of a bill or payment (Alt+Shift+A all of them).
  if(e.shiftKey&&extrasHere){const x=e.code==='KeyA'?'all':extraList.find(([,code])=>code===e.code)?.[0];if(x&&hit(true,()=>toggleExtra(x)))return}
  if((e.code==='KeyW'||e.key==='w'||e.key==='W')&&hit(hasScaleBar,applyScaleWeight))return;
  if(e.code==='KeyS'&&!e.shiftKey&&hit(true,()=>formEl?.requestSubmit()))return;
  if((e.code==='KeyL'||e.code==='KeyA')&&hit(isDocument,addLine))return;
  if(e.code==='KeyD'&&!e.shiftKey&&hit(isDocument&&lines.length>0,()=>removeLine(editIndex>=0?editIndex:lines.length-1)))return;
  if(e.code==='KeyN'&&hit(isDocument,()=>{clearLine();formError='';focusField('input[aria-label="Product"]')}))return;
  if((e.code==='KeyU'||e.key==='u'||e.key==='U')&&hit(isDocument,()=>{const prodInput=formEl?.querySelector<HTMLInputElement>('input[aria-label="Product"]');const txt=(prodInput?.value||lineDescription||'').trim();if(txt){typeProduct(txt);toast.success(`Using custom product: “${titleWords(txt)}”`,{duration:1500})}}))return;
  if((e.code==='KeyF'||e.key==='f'||e.key==='F')&&hit((kind==='invoices'||kind==='payments')&&!imit,()=>{if(!customer){toast.info(`Choose a ${isVendor?(kind==='payments'?'vendor':'supplier'):'customer'} first`);return}fineModalOpen=true}))return;
  if(e.code==='KeyC'&&hit(entry==='retail',fineFromPrice))return;
  if(kind==='works'){
   const rows=hasPieces(workType)?pieceRows:itemRows;
   if(e.code==='KeyA'&&hit(true,()=>void addWorkRow()))return;
   if(e.code==='KeyD'&&hit(rows.length>0,()=>{rows.pop()}))return;
  }
  const mode=({Digit1:'cash',Digit2:'fine',Digit3:'cut'} as Record<string,PayPart['mode']>)[e.code];
  if(mode&&hit(kind==='payments'&&(!imit||mode==='cash'),()=>void addRow(mode)))return;
  if(e.code==='KeyR'&&e.shiftKey&&hit(kind==='payments',()=>{const next=payFlow==='received'?'paid-vendor':payFlow==='paid-vendor'?'paid-customer':'received';direction=next==='received'?'received':'paid';payParty=next==='paid-vendor'?'vendor':'customer';invoiceId='';linkChosen=false}))return;
  if(e.code==='KeyR'&&e.shiftKey)hit(kind==='commodities'&&!start.paymentId,()=>formEl?.querySelector<HTMLInputElement>('input[name="direction"]:not(:checked)')?.click());
 }
 // Alt+C on a retail line: the price typed in Fine rate is for the line's touch + wastage; it becomes the 100% fine rate.
 // 72 + 5 = 77% at ₹100 / g is ₹129.87 / g fine, so the line's rate fine comes back to ₹100.
 function fineFromPrice(){const pct=(lineTouch||0)+(lineWastage||0);
  if(!(lineFineRate||0)||pct<=0){formError='Enter the purity, wastage and the price per gram at that purity in Fine rate, then press Alt+C.';return}
  lineFineRate=Math.round(lineFineRate!*10000/pct)/100;formError=''}
 // Enter in a line field adds the line; Enter in the product search picks it, and on a bag weight adds a bag row.
 function lineKey(e:KeyboardEvent){const t=e.target as HTMLElement;if(e.key!=='Enter'||t.tagName!=='INPUT')return;e.preventDefault();if(t.getAttribute('role')!=='combobox'&&!t.closest('[data-bags]'))addLine()}
 // Enter on a bag weight moves to the next bag row, adding one at the end, so typing keeps flowing.
 async function bagEnter(e:KeyboardEvent,i:number){if(e.key!=='Enter')return;e.preventDefault();if(i===bagRows.length-1)bagRows.push(bagRow());await tick();document.querySelectorAll<HTMLInputElement>('[data-bag-count]')[i+1]?.focus()}
 function addLine(){
  // Its product or that product's racks are still on their way (BillLists): the line goes on once they are here.
  const id=lineProduct;
  if(placing||(lists&&id&&!lists.knows([id]))){(placing??lists!.stock([id])).then(()=>{if(lineProduct===id)putLine()},e=>{formError=(e as Error).message});return}
  putLine()}
 function putLine(){
  const input=lineInput();
  const hasProd=!!product||!!lineDescription.trim();
  // An invoice's product may have no purity yet: it is given for purity, or gets one before the invoice is confirmed.
  const blank=canTouch&&entry!=='retail'&&!lineTouch;
  if(imit?(!hasProd||input.weightMg<0||input.weightMg+input.pieces<1):(!hasProd||(input.touchBps<1&&!blank)||input.touchBps>10000||input.weightMg<1)){formError=imit?`Choose or type a product, and a ${entry==='full'?'weight':'quantity'} or pieces.`:`Choose or type a product, a ${entry==='full'?'weight':'quantity'} and a purity of 0.01–100%.`;return}
  if(input.bags.some(b=>b.count<1||b.bagWeightMg<0)){formError='Each bag row needs a number of bags and a bag weight.';return}
  if(input.wastageBps<0||input.wastageBps>10000||input.ratePaise<0){formError='Wastage and rate cannot be negative.';return}
  if((input.rateType==='piece'||byPiece)&&input.pieces<1){formError='Enter the number of pieces for a per-piece rate.';return}
  if(entry==='tax'&&(input.ratePaise<1||!(input.taxBps!<=10000&&input.taxBps!>=0)||!new RegExp(`^(?:${patterns.hsn})?$`).test(input.hsn!))){formError='Enter a rate, an HSN code of 4–8 digits and a GST of 0–100%.';return}
  if(entry==='retail'&&lineRetailUnit&&input.pieces<1){formError='Enter the number of pieces for a rate a piece.';return}
  if(isRetail&&!imit&&lineRetailUnit!=='fixed'&&input.fineRatePaise!<1){formError='Enter the current fine rate per gram.';return}
  if(!hasProd)return;
  const line=priceLine(product??{id:'',name:lineDescription,metal:recordMetal,hsn:lineHsn,taxBps:Math.round((lineGst||0)*100)},input);if(imit?line.netWeightMg<0||(!line.netWeightMg&&line.pieces<1):line.netWeightMg<1){formError=lineTests.length?'Net weight must be more than zero; check the bags and the samples given for purity.':'Net weight must be more than zero; check the bags.';return}
  if(samplesMg(line,false)>line.netWeightMg){formError='The samples given for purity weigh more than the product.';return}
  if(kind==='orders'){const to=imit||!lineTouchTo?0:Math.round(lineTouchTo*100);if(to&&(to<line.touchBps||to>10000)){formError='Purity up to runs from the purity to 100%; leave it blank for one purity.';return}
   // An edited line keeps the low stock rows it was ordered for while it stays the same product.
   const was=editIndex>=0?lines[editIndex]:undefined;line.label=lineLabel.trim()||undefined;line.note=lineNote.trim()||undefined;line.touchToBps=to&&to!==line.touchBps?to:undefined;line.lowFor=was?.productId&&was.productId===line.productId?was.lowFor:undefined}
  line.tag=lineTag||undefined;
  line.tags=lineTags.length?[...lineTags]:undefined;
  if(!line.tag&&!line.tags?.length&&lineRemoveRangeId&&lineRemoveCount>0&&(kind==='invoices'||kind==='retail')&&!stockIn){
   const avail=lineRemoveRangeId==='_all'?(prodLabelSum?.total.pieces??0):(rangeStockOptions.find(x=>x.id===lineRemoveRangeId)?.pieces??0);
   const already=lines.reduce((s,l,idx)=>idx!==editIndex&&l.productId===product?.id&&l.rangeId===lineRemoveRangeId?(s+(l.rangeRemoveCount??0)):s,0);
   if(Math.round(lineRemoveCount)+already>avail){formError=`Only ${Math.max(0,avail-already)} barcode piece${avail-already===1?'':'s'} left in the selected range.`;return}
   line.rangeId=lineRemoveRangeId;
   line.rangeRemoveCount=Math.round(lineRemoveCount);
  }else{
   line.rangeId=undefined;
   line.rangeRemoveCount=undefined;
  }
  const at=editIndex>=0?editIndex:lines.length;lines[at]=line;
  const empty=emptyNote(line);if(empty)toast.warning(empty,{id:'line-empty'});
  if(blank&&!samplesOut(line))toast.info(`${line.description} has no purity yet`,{id:'line-touch',description:'Give it for purity, or type its purity before you confirm the invoice.',action:{label:'Give for purity',onClick:()=>{if(lines[at])picked=[at];touchOpen=true}}});
  clearLine();formError='';
  const next=scanQueue.shift();if(next)loadScan(next);else setTimeout(()=>focusField('input[aria-label="Product"]'));
 }
 function clearLine(){lineTests=[];linePlus=0;lineTag='';lineTags=[];lineRemoveRangeId='';lineRemoveCount=0;rangeListOpen=false;rangeLabels=[];removeBarcodesOpen=false;selectedRangeLabelIds=[];lineLabel='';lineNote='';lineTouchTo=undefined;lineProduct='';lineDescription='';lineWeight=undefined;bagRows=[bagRow()];bagsOpen=false;lineTouch=undefined;lineStockTouch=undefined;lineWastage=undefined;lineRate=undefined;linePieces=undefined;lineHsn='';lineGst=undefined;lineRack=nextRack;rackAuto=false;editIndex=-1;lineRetailUnit='';lineVariant=''}
 // Edit puts a line's values back into the line entry; "Update line" puts it back in its place.
 function editLine(i:number){const l=lines[i];editIndex=i;lineTests=[...(l.tests??[])];linePlus=l.touchBps||l.stockTouchBps?0:l.stockPlusBps??0;lineTag=l.tag??'';lineTags=[...(l.tags??[])];lineRemoveRangeId=l.rangeId??'';lineRemoveCount=l.rangeRemoveCount??0;rangeListOpen=false;rangeLabels=[];removeBarcodesOpen=!!(l.rangeId||l.tags?.length);selectedRangeLabelIds=[];lineLabel=l.label??'';lineNote=l.note??'';lineTouchTo=l.touchToBps?l.touchToBps/100:undefined;lineProduct=l.productId||'';lineDescription=l.productId?'':(l.description||'');const u=lineUnit(l.rateType);lineWeight=toUnit(l.weightMg,u);bagRows=l.bags.length?l.bags.map(b=>bagRow(b.count,toUnit(b.bagWeightMg,u))):[bagRow()];bagsOpen=l.bags.length>0;lineTouch=l.touchBps/100;lineStockTouch=l.stockTouchBps?l.stockTouchBps/100:undefined;lineWastage=l.wastageBps/100;if(l.rateType==='weight'||l.rateType==='piece')lineRateType=l.rateType;lineRate=l.ratePaise||l.rateMilli?(l.rateType==='weight'?rateToUnit(l.ratePaise,wUnit):rateRupees(l.ratePaise,l.rateMilli)):undefined;linePieces=l.pieces||undefined;lineHsn=l.hsn;lineGst=l.taxBps/100;if(l.fineRatePaise||l.fineRateMilli)lineFineRate=rateRupees(l.fineRatePaise,l.fineRateMilli);lineRetailUnit=l.retailUnit??'';lineVariant='';lineRack=l.rackId;rackAuto=false;formError='';if(lists)quietly(lists.stock([lineProduct]));setTimeout(()=>{weightEl?.focus();weightEl?.select()})}
 function removeLine(i:number){lines.splice(i,1);picked=[];if(i===editIndex)clearLine();else if(i<editIndex)editIndex--}
 // Lines ticked in the table change together: removed, or given one wastage, rate or touch (blank leaves it as it is). Each is
 // priced again as Add line would, keeping its label, note and the stock touch it takes from. A purchase or a sales return brings
 // stock in, so there the stock, and the rack it goes on, follow the new touch, unless the line names a stock touch of its own.
 let picked=$state<number[]>([]);let bulkWst=$state<number>();let bulkRate=$state<number>();let bulkTouch=$state<number>();
 // The thousandths go with the paise, also when there are none: they win over the paise, so a line that had some kept its old rate.
 const bulkRateOf=(l:Line,v:number)=>{const s=rateSplit(v);return l.rateType==='weight'?{ratePaise:rateFromUnit(v,wUnit),rateMilli:undefined}:{ratePaise:s.paise,rateMilli:s.milli||undefined}};
 async function applyBulk(){
  if(!picked.length)return;
  if(lists)try{await lists.fetch('products',picked.map(i=>lines[i]?.productId??''))}catch(e){toast.error((e as Error).message);return}
  const wst=bulkWst===undefined||bulkWst===null||Number.isNaN(bulkWst)?undefined:Math.round(bulkWst*100);
  const touch=imit||bulkTouch===undefined||bulkTouch===null||Number.isNaN(bulkTouch)?undefined:Math.round(bulkTouch*100);
  const rate=bulkRate===undefined||bulkRate===null||Number.isNaN(bulkRate)?undefined:bulkRate;
  if(wst===undefined&&touch===undefined&&rate===undefined){toast.warning('Enter a wastage, rate or purity to give the selected lines.');return}
  if((wst!==undefined&&(wst<0||wst>10000))||(touch!==undefined&&(touch<1||touch>10000))||(rate!==undefined&&rate<0)){toast.error('Wastage is 0–100%, purity 0.01–100%, and a rate cannot be negative.');return}
  for(const i of picked){const l=lines[i];if(!l)continue;const p=products.find(x=>x.id===l.productId);
   const stockAt=l.stockTouchBps||l.touchBps;const t=touch??l.touchBps;
   const input={...l,wastageBps:l.rateType==='qty'||imit?l.wastageBps:(wst??l.wastageBps),touchBps:t,stockTouchBps:!stockIn&&l.rateType!=='qty'&&touch!==undefined&&stockAt!==t?stockAt:l.stockTouchBps||(!l.touchBps&&t&&l.stockPlusBps?t+l.stockPlusBps:0),...(rate===undefined?{}:bulkRateOf(l,rate))};
   lines[i]={...priceLine(p??{id:'',name:l.description,metal:l.metal,hsn:l.hsn,taxBps:l.taxBps},input),label:l.label,note:l.note,touchToBps:l.touchToBps,lowFor:l.lowFor,tag:l.tag}}
  toast.success(`${picked.length} line${picked.length===1?'':'s'} changed`);bulkWst=bulkRate=bulkTouch=undefined;
 }
 // The ticked lines of a purchase or a sales return go on a rack, temporary or normal (GoToRack). Here the lines only note it, at the
 // touch they have: a Pending invoice leaves stock and racks alone until it is confirmed, and confirming it (or saving one already
 // confirmed) puts each line's weight in stock and on its rack at its stock touch. A product that is only typed has no stock to place.
 function goToRack(rack:ERPRecord){
  const go=picked.filter(i=>lines[i]?.productId),typed=picked.length-go.length;
  for(const i of go)lines[i]={...lines[i],rackId:rack.id,rackName:rack.name};
  if(go.length)toast.success(`${go.length} product${go.length===1?'':'s'} go${go.length===1?'es':''} on ${rack.name} ${posted?'when you save':kind==='estimates'?'once the estimate becomes an invoice':'once the invoice is confirmed'}`);
  if(typed)toast.warning(`${typed} line${typed===1?' is':'s are'} not in your products, so no rack takes ${typed===1?'it':'them'}`);
  if(go.length){picked=[];rackAll=false}
 }
 // A rack made from the bill itself (v1.90): Create a rack ticks every product of it that is saved and asks the new rack's name.
 let rackAll=$state(false);
 let rackable=$derived(kind==='invoices'&&stockIn&&canRack&&lines.some(l=>l.productId));
 const rackFromBill=()=>{picked=lines.flatMap((l,i)=>l.productId?[i]:[]);rackAll=true};
 const createRack=async(name:string,temp:boolean)=>normalize((await store!.create('racks',{...blankRecord('racks'),name,metal:recordMetal,temp})).data);
 $effect(()=>{if(!picked.length)rackAll=false});
 // Samples given for purity (TouchGive): each goes on its own line, which is priced again, as one taken before the invoice's weight makes
 // the line lighter. The line keeps everything else it had, but for its points for stock, which were said with the sample: stock keeps the
 // goods that far from the purity typed on the line, or, while there is none, from the one that is found. An imitation metal has no purity.
 let canTouch=$derived(kind==='invoices'&&!imit);let touchOpen=$state(false);
 let touchOut=$derived(kind==='invoices'?lines.reduce((s,l)=>s+samplesOut(l),0):0);
 // Some product's purity is still to come: saving after purity is what this invoice needs, so that button leads.
 let touchFirst=$derived(canTouch&&touchOut>0&&(!!start.afterTouch||lines.some(l=>!l.touchBps)));
 function setTests(i:number,tests:TouchTest[]){const l=lines[i];if(!l)return;
  lines[i]=priceLine({id:l.productId,name:l.description,metal:l.metal,hsn:l.hsn,taxBps:l.taxBps},{...l,tests:tests.length?tests:undefined});if(i===editIndex)lineTests=tests}
 function giveTouch(rows:Map<number,Given>){for(const [i,{test,plusBps}] of rows){const l=lines[i];
   if(plusBps!==undefined&&plusBps!==pointsOf(l)){lines[i]=l.touchBps?{...l,stockTouchBps:plusBps?l.touchBps+plusBps:0}:{...l,stockTouchBps:0,stockPlusBps:plusBps};
    if(i===editIndex){linePlus=l.touchBps?0:plusBps;lineStockTouch=l.touchBps&&plusBps?(l.touchBps+plusBps)/100:undefined}}
   setTests(i,[...(l.tests??[]),test])}
  picked=[]}
 function deleteBulk(){if(!picked.length)return;const n=picked.length;const keep=new Set(picked);lines=lines.filter((_,i)=>!keep.has(i));picked=[];clearLine();toast.success(`${n} line${n===1?'':'s'} removed`)}
 // A line with no wastage or no rate is allowed, but it says so (and its cells show red in the table).
 const emptyNote=(l:Line)=>{const miss=[l.rateType!=='qty'&&!imit&&!l.wastageBps&&'wastage',!l.ratePaise&&!l.rateMilli&&(l.rateType==='retail'?'labour':'rate')].filter(Boolean);return miss.length?`${l.description}: ${miss.join(' and ')} ${miss.length>1?'are':'is'} empty.`:''};
 // A new piece or product row on work, with its name ready to type in.
 async function addWorkRow(){if(hasPieces(workType))pieceRows.push({name:'',pieces:undefined,rate:undefined});else itemRows.push({productId:'',name:'',weight:undefined,touch:undefined});await tick();const names=formEl?.querySelectorAll<HTMLInputElement>(hasPieces(workType)?'input[aria-label="Piece name"]':'input[aria-label^="Work product"]');names?.[names.length-1]?.focus()}
 // A new payment row, with its first field ready to type in.
 async function addRow(mode:PayPart['mode']){payRows.push({mode,method:'Cash'});await tick();formEl?.querySelector<HTMLInputElement>(`[data-pay-row="${payRows.length-1}"] input`)?.focus()}
 // Photos go up three at a time and keep the order they were picked in; one that fails leaves the others added.
 let upDone=$state(0),upAll=$state(0);
 async function upload(e:Event){const input=e.currentTarget as HTMLInputElement;const files=[...input.files||[]].slice(0,8-images.length);if(!files.length)return;uploading=true;formError='';upDone=0;upAll=files.length;const got:(string|undefined)[]=new Array(files.length);let next=0,failed='';
  const worker=async()=>{while(next<files.length){const i=next++;try{got[i]=await addImage(files[i])}catch(err){failed||=(err as Error).message}finally{upDone++}}};
  try{await Promise.all(Array.from({length:Math.min(3,files.length)},worker));for(const id of got)if(id&&images.length<8)images.push(id);if(failed)formError=failed}finally{uploading=false;input.value=''}}
 // What is saved is being read first (save): the buttons say so.
 let reading=$state(false);let holding=$derived(busy||uploading||reading);
 async function save(e:SubmitEvent){
  e.preventDefault();formError='';
  // Save & Print, Save & Instant Print or Save & PDF; Save, Enter, Alt S and Ctrl Enter only save.
  // Save as pending (an invoice's and a work's second button) keeps it Pending: nothing posts until it is confirmed or finished.
  // Save after purity keeps an invoice Pending too, and the last purity entered for it confirms it.
  const touchSave=kind==='invoices'&&(e.submitter as HTMLButtonElement|null)?.value==='touch';
  const pendingSave=touchSave||((kind==='invoices'||kind==='works')&&(e.submitter as HTMLButtonElement|null)?.value==='pending');
  const after=(pendingAfterSave||(pendingSave?undefined:(e.submitter as HTMLButtonElement|null)?.value||undefined)) as AfterSave|undefined;
  pendingAfterSave=undefined;
  const f=new FormData(e.currentTarget as HTMLFormElement);const s=(k:string)=>String(f.get(k)??'').trim();
  // A bill's tax and its stock check read its products, which may still be on their way (BillLists). When they cannot be read, the API
  // still checks the stock.
  const late=lists&&isDocument?lines.map(l=>l.productId).filter(id=>!lists.knows([id])):[];
  if(lists&&late.length){if(reading)return;reading=true;await lists.stock(late).catch(()=>{/* the API checks it */});reading=false}
  // A work's partner, step and prices, and the partner of a bill being changed, are found in what loads behind the form. Without them the
  // partner would go, and a finished step open again, so a save this early waits for them.
  const linked=kind==='works'&&processId?processProduct:'';
  if(store&&(!listsIn&&isDocument&&!!affiliateId||kind==='works'&&(!worksIn||!!works&&!works.has(linked)))){if(reading)return;reading=true;const was=filled();
   try{await Promise.all([store.need(behind),works?.need(firstProduct),works?.need(linked)]);await tick()}catch(err){formError=(err as Error).message;return}finally{reading=false}
   if(newWork&&filled()!==was){formError='The template and rates of the last work were filled in just now. Check them, then save again.';return}}
  // The stock of a work's products, when it comes off with this save: as with a bill, the API checks what cannot be read here.
  const taken=lists&&kind==='works'&&removeStock?itemRows.map(p=>p.productId).filter(id=>!lists.knows([id])):[];
  if(lists&&taken.length){if(reading)return;reading=true;await lists.fetch('products',taken).catch(()=>{/* the API checks it */});await tick();reading=false}
  // Inputs show rupees, percent and the metal's unit; records keep paise, hundredths of a percent and milligrams.
  const scaled=(k:string,by:number)=>Math.round(Number(f.get(k)||0)*by);
  const r:ERPRecord={...start};
  if(hasMetal)r.metal=recordMetal;
  // Pending is kept as a draft: saved as pending it stays so; saved with the main button a Pending invoice is confirmed.
  if(kind==='invoices')r.status=pendingSave?'draft':editing&&start.status==='draft'?'issued':start.status;
  for(const key of ['name','businessName','email','address','city','state','gstin','username','category','group','purity','hsn','qrCode','method','date','dueDate','notes'] as const)if(f.has(key))r[key]=s(key);
  for(const key of ['openingPaise','creditLimitPaise','debitLimitPaise','saleRatePaise','purchaseRatePaise','ratePaise','amountPaise','taxBps','saleWastageBps','purchaseWastageBps'] as const)if(f.has(key))r[key]=scaled(key,100);
  for(const key of ['openingFineGoldMg','openingFineSilverMg','minStockMg','weightMg','returnMg','netMg','fineMg','clearMg'] as const)if(f.has(key))r[key]=scaled(key,mgPer(wUnit));
  if(f.has('phones'))r.phones=s('phones').split(',').map(x=>x.trim()).filter(Boolean);
  if(kind==='expenses')r.direction=flow;
  // A state is picked from the list, or left blank (the API checks it again).
  if(f.has('state')&&r.state&&!stateOf(r.state)){formError='State: choose the state from the list, or leave it blank.';return}
  if(f.has('state'))r.state=stateOf(r.state)||'';
  // An order with a delivery date can keep a reminder of it in Annex Reminder; without a date there is nothing to remind of.
  if(kind==='orders'&&hasFeature('reminders'))r.remind=f.get('remind')==='on'&&!!s('dueDate');
  // A metal the company added keeps its opening fine by name; the other metals' stay as they were.
  if(f.has('openingFine'))r.openingFine={...start.openingFine,[recordMetal]:scaled('openingFine',mgPer(wUnit))};
  // A customer's opening amount is kept per metal: this one is the metal the form is in; the others stay.
  if(kind==='customers')r.openingAmounts={...start.openingAmounts,[recordMetal]:scaled('openingPaise',100)};
  // Fine limits are per metal too: this metal's from the form, the others' as they were.
  if(kind==='customers'&&f.has('creditFineMg'))r.creditFineMg={...start.creditFineMg,[recordMetal]:scaled('creditFineMg',mgPer(wUnit))};
  if(kind==='customers'&&f.has('debitFineMg'))r.debitFineMg={...start.debitFineMg,[recordMetal]:scaled('debitFineMg',mgPer(wUnit))};
  if(kind==='employees'){r.templateIds=[...employeeTpl];r.employeeType=empType;r.affInvoiceBps=0;r.affWorks=[];
   if(empType==='affiliate'){if((affInvoice??0)<0||(affInvoice??0)>100||affWork.some(x=>(x.value??0)<0||(x.mode==='pct'&&(x.value??0)>100))){formError='Commissions are 0–100%, or an amount of zero or more.';return}
    r.affInvoiceBps=Math.round((affInvoice||0)*100);r.affWorks=affWork.filter(x=>x.value).map(x=>({templateId:x.templateId,mode:x.mode,value:Math.round((x.value||0)*100)}))}}
  if(kind==='customers'){
   // Sent only when it changed, blank to take it back: an answer given on the AES page since the form opened stays.
   if(editing&&aesOk===(start.aesOk??''))delete r.aesOk;else r.aesOk=aesOk;
   r.partyType=partyType;if(!editing)r.metals=[recordMetal];if(!r.phones.length){formError='Enter at least one phone number for the customer.';return}}
  if(kind==='products'){r.images=[...images];r.taxByPrice=!!gstSet.priceSlab&&prodByPrice;if(imit?stockLines.length>1||stockLines.some(x=>x.weightMg<0||(x.pieces??0)<0||(!editing&&x.weightMg+(x.pieces??0)<1)):stockLines.some(x=>x.touchBps<1||x.touchBps>10000||x.weightMg<(editing?0:1))||new Set(stockLines.map(x=>x.touchBps)).size!==stockLines.length){formError=imit?'Enter the stock as a weight and pieces of zero or more.':'Each stock line needs its own purity (0.01–100%) and a weight.';return}
   if(editing){r.stockMoves=stockMoves;r.stockReason=stockReason.trim()}else r.stocks=stockLines;
   // Catalog: public (on every shopping link's site, which prices it by its own rules) or not. What it held for links before sites stays as stored.
   r.sell={...(start.sell??{}),noLinks:!sellLinks};
   r.retail=retailPriceOf(retailForm);if(r.retail.variants.some(v=>!v.name)){formError='Retail price: name every variant.';return}
   const wr=weightRanges.filter(x=>x.name.trim()||x.min!==undefined||x.max!==undefined||x.size.trim()||x.sizesText.trim()).map(x=>({id:x.id,name:x.name.trim(),minMg:fromUnit(x.min,wUnit),maxMg:fromUnit(x.max,wUnit),size:x.size.trim(),sizes:x.sizesText.split(',').map(s=>s.trim()).filter(Boolean)}));
   if(wr.some(x=>x.minMg<0||x.maxMg<0||(x.maxMg>0&&x.maxMg<x.minMg))){formError='Weight range: maximum must be at least the minimum.';return}
   r.rangeType=rangeType;
   r.weightRanges=wr;
}
  if(kind==='racks'){
   r.rackQty=rackQty;r.box=isBox;r.boxWeightMg=fromUnit(boxWeight,wUnit);r.temp=isTemp&&!isBox;
   if(rackMany&&!editing){if(!rackNames.length){formError='Enter numbers from low to high, up to 100 racks at a time.';return}try{await submit(rackNames.map(name=>({...r,name:titleWords(name),qrCode:''})))}catch(err){formError=(err as Error).message}return}
   r.rackItems=rackRows.filter(x=>x.productId||x.weight||x.pieces).map(x=>({productId:x.productId,productName:products.find(p=>p.id===x.productId)?.name||'',touchBps:imit?0:Math.round((x.touch||0)*100),weightMg:counts.weight?fromUnit(x.weight,wUnit):0,...(counts.pieces?{pieces:Math.round(x.pieces||0)}:{})}));
   const need=counts.weight&&counts.pieces?'a weight or pieces':counts.weight?'a weight':'a number of pieces';
   if(r.rackItems.some(x=>!x.productId||(!imit&&(x.touchBps<1||x.touchBps>10000))||x.weightMg<0||(x.pieces??0)<0||x.weightMg+(x.pieces??0)<1||(counts.weight&&!counts.pieces&&x.weightMg<1)||(counts.pieces&&!counts.weight&&(x.pieces??0)<1))){formError=`Each rack line needs a product${imit?'':', a purity of 0.01–100%'} and ${need}.`;return}
   r.keepStock=keepStock;if(editing)r.rev=start.rev}
  // A category keeps the list's spelling (Ear-Rings); the API checks it is on the list.
  for(const key of ['name','businessName','category','city','state'] as const)if(key!=='category'||kind!=='products')r[key]=titleWords(r[key]);
  // A retail bill's new customer is saved last, so a bill that cannot save leaves no customer behind.
  const phones=shopper.phones.split(',').map(x=>x.trim()).filter(Boolean);
  if(isRetail&&!customerId&&(titleWords(shopper.name).length<2||!phones.length||phones.some(p=>!validPhone(p)))){formError=`Enter the ${kind==='retail'?"buyer's":'customer'} name and at least one valid phone number (7–15 digits each; separate multiple numbers with commas).`;return}
  if(isRetail&&shopper.state&&!stateOf(shopper.state)){formError='State: choose the state from the list, or leave it blank.';return}
  // A retail bill (its own table) keeps its buyer on the bill: no customer record is made or needed.
  if(kind==='retail'){r.customerId='';r.name=titleWords(shopper.name);r.businessName=titleWords(shopper.businessName);r.phones=phones;r.city=titleWords(shopper.city);r.state=stateOf(shopper.state)||''}
  if(r.phones.some(p=>!validPhone(p))){formError='Each phone number needs 7–15 digits, using only digits, spaces, +, - and brackets. Separate numbers with commas.';return}
  if(r.email&&!validEmail(r.email)){formError='Enter a valid email with a supported domain (Gmail, Yahoo, Microsoft, anxme.in, etc.).';return}
  if(['invoices','estimates','payments','orders'].includes(kind)){if(!customerId&&!isRetail){formError=`Choose a ${isVendor?'vendor':'customer'} from the list.`;return}r.customerId=customerId}
  if(forEmployee){if(!customerId){formError='Choose an employee from the list.';return}r.customerId=customerId}
  if(kind==='wages'){
   // A weight below zero gives fine back, which only the weight balance can hold.
   r.weightMg=Math.max(0,wageMg);r.ratePaise=wageMg>0?Math.round((wageRate||0)*100):0;r.fineMg=wageFineMg;
   if(!r.amountPaise&&!wageMg){formError='Enter an amount or a weight.';return}
   if(wageMg&&!r.fineMg&&!r.ratePaise){formError=imit?'Enter the rate of the weight.':'Tick This is fine, or enter the rate of the weight.';return}
  }
  if(kind==='works'){
   const returnMg=workNum.returnMg??0;
   // A pending work may be half filled in: it needs only the employee and a name, and its amount and stock wait.
   r.pending=pendingSave;
   r.type=workType;r.templateId=templateId;r.name=titleWords(workName);if(r.name.length<2){formError='Enter a name for the work.';return}
   r.pieceRows=hasPieces(workType)?pieceOut():[];r.workItems=itemOut();r.removeStock=removeStock&&r.workItems.some(p=>p.productId);
   r.weightMg=workNum.weightMg??0;r.returnMg=returnMg;r.netMg=workNum.netMg??0;r.ratePaise=workRateSplit.paise;if(workRateSplit.milli)r.rateMilli=workRateSplit.milli;else delete r.rateMilli;
   r.open=openNow||pendingSave;r.doneDate=r.open?'':doneDate;if(r.doneDate&&r.date&&r.doneDate<r.date){formError='The return date cannot be before the work’s date.';return}
   if(r.workItems.some(p=>!p.name||p.weightMg<(pendingSave?0:1)||(p.hasReturn&&(p.returnMg??0)<0)||p.touchBps>10000)){formError='Each product row needs a product (picked or typed), a weight, non-negative return weight and a purity of 0–100%.';return}
   if(r.removeStock&&!imit&&!pendingSave&&r.workItems.some(p=>p.productId&&p.touchBps<1)){formError='Enter the purity of each product to take its weight off stock.';return}
   if(workShort.length&&!workWarned&&!pendingSave){workWarned=true;formError=workShortError;await tick();document.getElementById('stock-short')?.scrollIntoView({behavior:'smooth',block:'center'});return}
   r.processId=processProduct?processId:'';r.processProductId=r.processId?processProduct:'';
   // Left out, the step stays as it is (see finishedIt). Another step, or a tick somebody set, is always told.
   r.markDone=finished===undefined&&!markDone&&r.processId===start.processId?undefined:markDone;
   r.affiliateId=affiliateId;r.affiliateBps=0;if(partner&&!workRule){formError=`${partner.name} has no commission on this work's template. Set it on their page, or choose no partner.`;return}}
  if(isDocument){if(!lines.length){formError='Add at least one product line.';return}r.lines=lines.map(x=>({...x}));
   if(canTouch){const bare=lines.filter(l=>!l.touchBps),lost=bare.find(l=>!samplesOut(l));
    if(lost){formError=`${lost.description} has no purity: edit its line and type it, or give it for purity.`;return}
    if(bare.length&&!pendingSave){formError=`The purity of ${bare[0].description} has not come yet: press Save after purity, or type a purity to confirm the invoice at now.`;return}
    // Goods leave stock at the touch they are kept at, which the invoice confirmed by itself has to know.
    const from=touchSave&&docSign>0?bare.find(l=>l.productId&&!l.stockTouchBps):undefined;if(from){formError=`Edit the line of ${from.description} and pick the stock it goes from, as the invoice takes it out by itself once its purity comes.`;return}
    r.afterTouch=touchSave}
   r.type=kind==='invoices'||kind==='estimates'?invType:kind==='retail'?'retail':kind==='orders'&&invType==='purchase'?'purchase':'';r.noTax=(kind==='invoices'||kind==='retail'||kind==='estimates')&&noTax;r.discountPaise=discountPaise;if(discountPaise<0||discountPaise>subtotal){formError='The discount cannot be more than the bill.';return}}
  // Somebody whose role cannot read employees does not see the bill's partner, so the partner and their percent stay as they were.
  if(isDocument){r.affiliateId='';r.affiliateBps=0;if(earnsOnBill&&affiliateId&&store&&!canRead(store.user?.role??'','employees')){r.affiliateId=start.affiliateId;r.affiliateBps=start.affiliateBps}
   else if(earnsOnBill&&partner){r.affiliateId=partner.id;r.affiliateBps=Math.round((affiliatePct||0)*100);if(r.affiliateBps<1||r.affiliateBps>10000){formError=`Enter the commission of ${partner.name} on this bill: 0.01–100%.`;return}}}
  if(kind==='commodities'&&!start.paymentId){r.direction=metalDir;
   if(!isCheck){if(metalPurity!==undefined&&metalPurity!==null&&(metalPurity<0.01||metalPurity>100)){formError='Purity is 0.01–100%; leave it blank for 100%.';return}r.weightMg=metalFineMg;r.purity=`${Math.round((metalPurity||100)*100)/100}%`}
   if(!isCheck&&r.weightMg<1){formError='Enter a weight above zero.';return}}
  if(r.dueDate&&r.date&&r.dueDate<r.date){formError='The due date cannot be before the date.';return}
  if(kind==='payments'){
   // Rows left empty are dropped; a row with something in it needs all of its values.
   const used=parts.filter((_,i)=>payRows[i].amount||payRows[i].weight||payRows[i].rate||payRows[i].touch);
   if(!used.length){formError='Enter a cash, fine or fine cut row.';return}
   if(used.some(p=>p.touchBps!==undefined&&(p.touchBps<1||p.touchBps>10000))){formError='Purity is 0.01–100%; leave it blank for 100%.';return}
   if(used.some(p=>p.mode==='cash'?!p.amountPaise:!p.fineMg||(p.mode==='cut'&&(p.rateKgPaise||p.ratePaise)<1))){formError='Each cash row needs an amount, each fine row a weight, and each fine cut row a weight and a rate per gram above zero. Amounts and weights may be minus (given back) but not zero.';return}
   if(invoice&&cashPaise>due(invoice)){formError=`Cash is more than the ${money(due(invoice))} due on ${invoice.code}.`;return}
   r.direction=direction;r.parts=used;r.invoiceId=cashPaise>0?invoiceId:'';
   // A cash counter belongs to the cash it counted; changing that cash drops it.
   if(start.cash?.length&&(start.parts.find(p=>p.method==='Cash')?.amountPaise??0)!==used.find(p=>p.method==='Cash')?.amountPaise){r.cash=[];r.returnPaise=0}
  }
  if(Object.values(r).some(v=>typeof v==='number'&&!Number.isSafeInteger(v))){formError='Check the numbers you entered.';return}
  if(kind==='works'&&!pendingSave&&!(await askPrices(r)))return;
  // Saving issues the bill: what is short shows now and stops this save. Saving again sends it, and the API decides.
  // Saved as pending, nothing posts, so shortages wait for its confirmation.
  if(shortages.length&&!issuing&&!pendingSave){issuing=true;formError=shortError;await tick();document.getElementById('stock-short')?.scrollIntoView({behavior:'smooth',block:'center'});return}
  issuing=true;
  try{
   if(kind==='invoices'&&isRetail&&!customerId){
    // Someone who has bought before, same name and phone, is not a new customer. In a long list the phone finds them.
    if(lists&&!lists.whole('customers')&&phones[0])await lists.find('customers',phones[0]).catch(()=>[]);
    const name=titleWords(shopper.name),known=customers.find(c=>c.name===name&&c.phones.some(p=>phones.includes(p)));
    customerId=known?.id??(await addCustomer({...blankRecord('customers'),name,businessName:titleWords(shopper.businessName),phones,city:titleWords(shopper.city),state:stateOf(shopper.state)||'',metals:[recordMetal]})).id;
    r.customerId=customerId;
   }
   if(kind==='products'&&productCategory&&newCatColors[productCategory]&&store&&!store.categories.some(c=>c.toLowerCase()===productCategory.toLowerCase())){
    await store.saveCategories([...store.categories,productCategory],{...(store.company.categoryColors??{}),[productCategory]:newCatColors[productCategory]});
   }
   // Taken before the save, as the page has moved on once it is done.
   const files=orderFiles,to=store,done=await submit(r,after);
   if(done&&to&&files.length)void sendWaiting(to,done,files);
  }catch(err){formError=(err as Error).message}
 }
</script>
{#snippet roomLeft()}{#if limitsAfter.length}<section class={['grid gap-2.5 rounded-md border px-3 py-2.5 text-sm transition-colors',limitAfter==='over'?'border-red-500/50 bg-red-500/10':limitAfter==='near'?'border-amber-500/50 bg-amber-500/10':'']} aria-label="Limits" role={limitAfter==='over'?'alert':undefined}>
 {#if limitAfter!=='active'}<h4 class={['flex items-center gap-1.5 font-medium',limitAfter==='over'?'text-red-700':'text-amber-800']}><TriangleAlert class="size-4 shrink-0"/>{limitHead}</h4>{/if}
 <LimitBars uses={limitsAfter}/>
</section>{/if}{/snippet}
{#snippet head(icon:typeof Gem,title:string,note?:string)}{const Icon=$derived(icon)}<div class="form-card-head"><h3><Icon class="text-muted-foreground size-4"/>{title}</h3>{#if note}<p>{note}</p>{/if}</div>{/snippet}
{#snippet metalBadge()}<span class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium"><span class={['metal-dot',recordMetal.toLowerCase()]}></span>{recordMetal}</span>{/snippet}
<!-- The party's contact details; their balance before and after is in the summary. -->
{#snippet partyFacts(c:ERPRecord)}<dl class="grid gap-x-4 gap-y-2 rounded-md bg-muted px-3 py-2.5 text-sm sm:grid-cols-[2fr_1fr]"><div><dt class="label">Phone and address</dt><dd class="font-medium break-words">{[c.phones.join(', '),c.address,c.city,c.state].filter(Boolean).join(' · ')||'—'}</dd></div><div><dt class="label">GSTIN</dt><dd class="font-medium">{c.gstin||'—'}</dd></div></dl>{/snippet}
<!-- A worked-out value in a row of inputs: never typed, so Tab passes over it. -->
<!-- A work's product rows (WorkProducts), in the work's fields on every template. -->
{#snippet workProducts()}<WorkProducts bind:rows={itemRows} bind:removeStock products={metalProducts} records={scannable} loading={lists?.waiting('products')} partial={!!lists&&!lists.whole('products')} search={workSearch} read={readCode} bring={bringScan} metal={recordMetal} {imit} given={workGiven} hold={holdOf} label={`work${editing?' '+start.code:''} · ${recordMetal}`} onfocusrow={i => (scaleTarget = { kind: 'work-item', index: i })} onfocusreturn={i => (scaleTarget = { kind: 'work-item-return', index: i })}/>{#if workShort.length}<StockShortages work shortages={workShort} unit="g" imitation={imit} code={start.code} {store} editLabel="Edit weight" onedit={editWorkRow} current={async()=>{await lists?.current()}}/>{/if}{@render heldNote(workHeld,heldRows,'work')}{/snippet}
<!-- What this bill or work and the other pending ones take together, where the stock does not hold it all. -->
{#snippet heldNote(rows:Shortage[],held:ReturnType<typeof heldOut>,word:string)}{#if rows.length}<div class="mt-3 rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-sm text-amber-800" role="status"><p class="font-medium">Stock kept for pending invoices or works</p><ul class="mt-1 grid gap-1 tabular-nums">{#each rows as s (s.key)}{const h=$derived(held[s.key])}<li><span class="font-medium" translate="no">{s.product.name}</span>{s.touchBps?` at ${percent(s.touchBps)}`:''}: {qtyLabel(s.haveMg+h.mg,s.havePcs+h.pcs)} in stock, {qtyLabel(h.mg,h.pcs)} held{h.codes.length?` by ${h.codes.slice(0,3).join(', ')}${h.codes.length>3?` and ${h.codes.length-3} more`:''}`:''}. This {word} takes {qtyLabel(s.needMg,s.needPcs)}, so {qtyLabel(s.shortMg,s.shortPcs)} will be missing for them.</li>{/each}</ul></div>{/if}{/snippet}
{#snippet worked(label:string,value:string)}<div class="field"><span class="label">{label}</span><div class="flex h-9 items-center justify-end rounded-md bg-muted px-2.5 font-medium tabular-nums">{value}</div></div>{/snippet}
{#snippet productField()}<div class="field col-span-full"><span class="label">{entry==='tax'?'Name':'Product'}</span><Combobox label="Product" placeholder={boxes.length?'Name, code, QR code or a box':'Name, code or QR code'} options={boxOptions.length?[...productOptions,...boxOptions]:productOptions} search={productSearch} loading={lists?.waiting('products')} rank={wanted} bind:value={lineProduct} typed={lineProduct?undefined:lineDescription} shape={titleWords} free={typeProduct} code={labelTyped} onchange={pickLine}/></div>{/snippet}
{#snippet touchChips()}{#if product&&holdOf(product)}<OnHold hold={holdOf(product)} stock={{mg:stockTotal(product),pcs:piecesOf(product.stocks)}}/>{/if}{#if product&&stockPanel&&lists&&!lists.knows([product.id])}<p class="label">Reading…</p>{:else if product&&stockPanel}<LineStock {product} {racks} {imit} touch={lineStock} rack={lineRack} {canStock} {canRack} {store} onpick={pickStock}/>{:else if touchPicks.length}<div class="flex flex-wrap items-center gap-1.5" role="group" aria-label="Suggested purities"><span class="label">{onRack.length?`On ${racks.find(r=>r.id===lineRack)?.name}`:'In stock'}:</span>{#each touchPicks as s}{const tag=$derived(touchTag(touches,s))}{const rack=$derived(takesRack&&!onRack.length?heaviestRack(s.touchBps):undefined)}<Button type="button" size="sm" variant={lineStock===s.touchBps?'default':'outline'} class="h-auto py-1 tabular-nums" onclick={()=>pickTouch(s)}>{s.touchBps?`${percent(s.touchBps)} · ${grams(s.weightMg)}`:qtyLabel(s.weightMg,s.pieces)}{rack?` · ${rack.name}`:''}{tag?` · ${tag}`:''}</Button>{/each}{#if touches.sorted.length>touches.top}<span class="label">+{touches.sorted.length-touches.top} more in the Purity list</span>{/if}</div>{:else if !product&&!productOptions.length&&(!lists||lists.whole('products'))}<p class="label">No {recordMetal.toLowerCase()} products yet. Add one under Products, or switch metal in the header.</p>{/if}{#if lineRanges.length}<p class="label tabular-nums">{stockIn?'Goes to':'Comes from'} range group{lineRanges.length===1?'':'s'} {lineRanges.join(', ')} at {percent(lineStock)}</p>{/if}{/snippet}
{#snippet rackField(wide=false)}<!-- wide: two columns of a row of narrow fields, as its search and its buttons need the room. -->{#if (kind==='invoices'||kind==='estimates')&&!isRetail&&extras.rack}<RackPicker class={wide?'col-span-2':''} label={stockIn?'Store on rack':'Take from rack'} choices={rackChoices} bind:value={lineRack} onchange={()=>{rackAuto=false;rackPicks++;if(takesRack&&lineRack&&touchPicks[0])pickTouch(touchPicks[0])}}/>{/if}{/snippet}
{#snippet stockPurity()}<label class="field"><span class="label">{stockIn?'Stored in stock at (%)':'Taken from stock at (%)'}</span><Input type="number" min="0.01" max="100" step="0.01" list="line-touches" placeholder={lineTouch?String(Number((lineTouch+linePlus/100).toFixed(2))):linePlus?`Purity ${points(linePlus)}`:'Same as purity'} bind:value={lineStockTouch}/></label>{/snippet}
{#snippet employeeField()}<div class="field"><span class="label">Employee: search by name, phone or code</span><Combobox label="Employee" placeholder="Start typing a name or phone" options={listsIn?customerOptions:customerOptions.filter(o=>o.value===customerId)} loading={!listsIn} bind:value={customerId} onchange={pickEmployee}/></div>
 {#if customer}<dl class="grid gap-1.5 rounded-md bg-muted px-3 py-2.5"><div class="sum-row"><dt>Balance now</dt><dd>{owed(basePaise,money)}</dd></div><div class="sum-row font-semibold"><dt>After this {kind==='wages'?'payment':'work'}</dt><dd>{owed(afterWork,money)}</dd></div>{#if showEmpWeight}<div class="sum-row border-t pt-1.5"><dt>Weight now ({recordMetal.toLowerCase()})</dt><dd>{owed(baseFine,grams)}</dd></div><div class="sum-row font-semibold"><dt>Weight after this {kind==='wages'?'payment':'work'}</dt><dd>{owed(afterEmpFine,grams)}</dd></div>{/if}</dl>
 {:else if listsIn&&!customers.length}<p class="label">No employees yet. Add one under Employees.</p>{/if}{/snippet}

<svelte:window onkeydown={keys}/>
<datalist id="line-rates">{#each lineRates as v (v)}<option value={v}></option>{/each}</datalist>
<datalist id="work-rates">{#each workRates as v (v)}<option value={v}></option>{/each}</datalist>
<datalist id="piece-rates">{#each pieceRates as v (v)}<option value={v}></option>{/each}</datalist>
<datalist id="work-names">{#each workNames as v (v)}<option value={v}></option>{/each}</datalist>
<form class="grid gap-4" onsubmit={save} bind:this={formEl}>
 <!-- Save sits at the top, next to the title and the way back, and stays in view while the form scrolls. The shortcuts are behind their
      button (or ?), as a list of all of them is longer than the bar. -->
 <div class="save-bar no-print" data-page-keys>
  <div class="mr-auto flex max-w-full min-w-0 items-center gap-2">{#if goBack}<Button variant="ghost" size="icon" class="-ml-2 shrink-0" aria-label="Back" title="Back" onclick={goBack}><ArrowLeft/></Button>{/if}<h2 class="min-w-0 truncate text-xl font-semibold tracking-tight">{editing?`Edit ${start.name&&!isDocument?start.name:start.code}`:`New ${isRetail?'retail invoice':kindLabels[kind].one.toLowerCase()}`}</h2>{#if hasMetal}{@render metalBadge()}{/if}</div>
  <Button variant="ghost" size="icon" class="max-lg:hidden" aria-label="Shortcuts" title="Shortcuts (?)" onclick={()=>shortcutsOpen=true}><KeyboardIcon/></Button>
  {#if kind==='invoices'&&(!editing||start.status==='draft')}<Button type="submit" variant="outline" value="pending" disabled={holding} title="Saves the bill as Pending: no stock moves and the customer's amount and fine stay as they are until you confirm it">Save as pending</Button>
   {#if touchOut}<Button type="submit" variant={touchFirst?'default':'outline'} value="touch" disabled={holding} title="Saves the bill as Pending; when the last purity is entered on the Purity Counter, it is confirmed by itself with that purity"><FlaskConical data-icon="inline-start"/>Save after purity</Button>{/if}
  {:else if kind==='works'&&(!editing||start.status==='draft')}
   <!-- Enter in a field presses the form's first submit button, so a plain Save stands before Save as pending, for the keyboard alone. -->
   <button type="submit" class="sr-only" tabindex="-1" aria-hidden="true" disabled={holding}>Save</button>
   <Button type="submit" variant="outline" value="pending" formnovalidate disabled={holding} title="Saves the work as Pending, filled in as far as it is: the employee's amount, product stock and the process's customer stay as they are until you finish it">Save as pending</Button>{/if}
  <Button type="submit" variant={touchFirst?'outline':'default'} disabled={holding}><Check data-icon="inline-start"/>{busy||reading?'Saving…':isRetail?'Save and take payment':kind==='invoices'&&(!editing||start.status==='draft')?'Save & confirm':kind==='works'&&start.status==='draft'?'Save & finish':editing?'Save changes':({payments:'Record payment',invoices:'Save invoice',estimates:'Save estimate',orders:'Place order',wages:'Pay money'} as Partial<Record<Kind,string>>)[kind]??'Save'}</Button>
  {#if printable}
   <PrintMenuButton
    onPrint={()=>triggerSaveWith('print')}
    onInstant={()=>triggerSaveWith('instant')}
    onPdf={()=>triggerSaveWith('pdf')}
    onSlip={kind==='retail'||(kind==='invoices'&&invoiceSign[invType]===1)?()=>triggerSaveWith('slip'):undefined}
    slipLabel="Save & delivery slip"
    instantEnabled={instantReady}
    instantDisabledReason={instantReason}
    busy={holding}
    label="Save & Print"
   />
  {/if}
  {#if shortLines}<p class="flex w-full flex-wrap items-center gap-1.5 rounded-md border border-amber-600/60 bg-amber-50 px-3 py-2 text-sm font-medium text-amber-900" role="alert"><TriangleAlert class="size-4 shrink-0"/>Not enough stock for {shortLines} line{shortLines===1?'':'s'}. <a class="underline" href="#stock-short" onclick={e=>{e.preventDefault();document.getElementById('stock-short')?.scrollIntoView({behavior:'smooth',block:'center'})}}>Add it under Lines</a> or change {shortLines===1?'that line':'those lines'}.</p>{/if}
 </div>
 <!-- The extra parts of a bill or payment, shown or hidden by a click or their Alt+Shift shortcut. -->
 {#if extrasHere}<div class="no-print flex flex-wrap items-center gap-1.5 text-xs">
  <SlidersHorizontal class="size-3.5 text-muted-foreground"/><span class="label">Show</span>
  {#each extraList as [x,code,label] (x)}{#if !(x==='rack'&&!(kind==='invoices'||kind==='estimates'))&&!(x==='scan'&&!isDocument)&&!(x==='rate'&&!isDocument)}<button type="button" class={['rounded-full border px-2 py-0.5',extras[x]?'border-black bg-black text-white':'text-muted-foreground hover:text-black']} aria-pressed={extras[x]} title={`Alt+Shift+${code.slice(3)}`} onclick={()=>toggleExtra(x)}>{label}</button>{/if}{/each}
 </div>{/if}
 {#if hasScaleBar && hasFeature('printing')}<ScaleBar onF9={applyScaleWeight} unit={wUnit} allowPieces={isDocument || (kind === 'racks' && counts.pieces) || (kind === 'products' && imit) || (kind === 'works' && hasPieces(workType))} />{/if}
 {#if kind==='customers'}
  <div class="grid gap-4 md:grid-cols-2" oninput={aesTyped}>
   <section class="form-card md:col-span-2 border-border/80 shadow-xs">
    <div class="form-card-head flex items-center justify-between pb-1">
     <h3><Network class="text-primary size-4"/>Annex Ecosystem</h3>
     <span class="rounded-full bg-primary/10 px-2 py-0.5 text-xs font-medium text-primary">AES Network</span>
    </div>
    <p class="text-muted-foreground text-xs -mt-1">Connect this customer with their AnnexOne account. Find them by Username, GSTIN, or Mobile number to automatically fill details and route invoices directly.</p>
    <div class="flex gap-2 pt-1">
     <div class="relative flex-1">
      <Search class="text-muted-foreground pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 opacity-60"/>
      <Input class="pl-8" aria-label="Username, GSTIN or Mobile number" maxlength={30} autocapitalize="none" autocomplete="off" placeholder="Search by Username, GSTIN, or Mobile number…" bind:value={aesQuery} onkeydown={e=>{if(e.key==='Enter'){e.preventDefault();void findAes()}}}/>
     </div>
     <Button type="button" variant="outline" disabled={aesBusy||!aesQuery.trim()} onclick={findAes}><Search data-icon="inline-start"/>{aesBusy?'Finding…':'Find business'}</Button>
    </div>
    {#if aesNote}<div class="flex flex-wrap items-start gap-2 rounded-md border border-emerald-500/30 bg-emerald-500/10 p-2.5 text-xs text-emerald-800"><CheckCircle2 class="size-4 shrink-0 mt-0.5 text-emerald-600"/><span class="min-w-44 flex-1">{aesNote}</span><Button type="button" size="sm" variant="outline" class="shrink-0" onclick={aesDrop}>Not this business</Button></div>{/if}
    {#if aesError}<div class="flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/10 p-2.5 text-xs text-destructive"><TriangleAlert class="size-4 shrink-0 mt-0.5"/><span>{aesError}</span></div>{/if}
    <label class="field max-w-sm pt-1"><span class="label flex items-center justify-between"><span>AnnexOne username</span><span class="text-[11px] text-muted-foreground">Optional ID</span></span><div class="relative"><span class="text-muted-foreground pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-sm font-semibold">@</span><Input class="pl-7" name="username" maxlength={30} pattern={patterns.username} title="3–30 letters, numbers, dots, hyphens or underscores" autocapitalize="none" autocomplete="off" placeholder="username" value={party.username}/></div></label>
   </section>

   <section class="form-card md:col-span-2 border-border/80 shadow-xs">
    <div class="form-card-head flex items-center justify-between pb-1">
     <h3><UserRound class="text-primary size-4"/>Customer details</h3>
     <span class="rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground">Primary Contact</span>
    </div>
    <p class="text-muted-foreground text-xs -mt-1">Core customer identity and contact information. Each word of a name starts with a capital letter.</p>
    <div class="grid gap-1.5 pt-1" role="radiogroup" aria-label="Type">
     <span class="label">Type: a customer buys from you, a vendor sells to you</span>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={partyType} onValueChange={v=>{if(v)partyType=v as typeof partyType}} aria-label="Party type">{#each Object.entries(partyTypeLabels) as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    </div>
    <div class="grid-form pt-1">
     <label class="field"><span class="label">Customer name *</span><Input name="name" required minlength={2} maxlength={160} value={party.name} oninput={title} autocomplete="off" placeholder="e.g. Ramesh Patel"/></label>
     <label class="field"><span class="label">Business / Shop name</span><Input name="businessName" maxlength={160} oninput={title} bind:value={businessName} placeholder="e.g. Patel Jewellers"/></label>
     <label class="field">
      <span class="label flex items-center justify-between">
       <span>Mobile / Phone numbers *</span>
       <span class="text-[11px] text-muted-foreground">Multiple allowed (comma separated)</span>
      </span>
      <div class="relative">
       <Input name="phones" type="tel" inputmode="tel" autocomplete="tel" required maxlength={300} value={party.phones} placeholder="+91 98765 43210, +91 22 2345 6789"/>
       <Phone class="text-muted-foreground pointer-events-none absolute right-2.5 top-1/2 size-4 -translate-y-1/2 opacity-40"/>
      </div>
      {#if fromContacts}<FromContacts form={{name:party.name,businessName,phones:party.phones,email:party.email,address:party.address,city:party.city,state:party.state}} onfill={partyFrom}/>{/if}
      <span class="text-[11px] text-muted-foreground">Supports calling and auto-linking username when customer joins AnnexOne</span>
     </label>
     <label class="field">
      <span class="label flex items-center justify-between">
       <span>Email address</span>
       <span class="rounded bg-muted px-1.5 py-0.5 text-[11px] text-muted-foreground">Gmail · Yahoo · Microsoft · anxme.in</span>
      </span>
      <div class="relative">
       <Input name="email" type="email" maxlength={254} value={party.email} placeholder="customer@gmail.com"/>
       <Mail class="text-muted-foreground pointer-events-none absolute right-2.5 top-1/2 size-4 -translate-y-1/2 opacity-40"/>
      </div>
     </label>
    </div>
   </section>

   <section class="form-card md:col-span-2 border-border/80 shadow-xs">
    <div class="form-card-head flex items-center justify-between pb-1">
     <h3><MapPin class="text-primary size-4"/>Address and GST</h3>
     <span class="rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground">Location & Taxes</span>
    </div>
    <p class="text-muted-foreground text-xs -mt-1">Bills to {company.state||'your state'} charge CGST and SGST; other states charge IGST. Without a state the customer counts as local.</p>
    <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4 pt-1">
     <label class="field sm:col-span-2"><span class="label">Street address</span><Input name="address" maxlength={500} value={party.address} placeholder="Shop No, Building, Street, Area"/></label>
     <label class="field"><span class="label">City</span><Input name="city" maxlength={80} value={party.city} oninput={title} placeholder="e.g. Rajkot"/></label>
     <div class="field"><span class="label">State</span><StatePicker name="state" bind:value={party.state}/></div>
     <label class="field sm:col-span-2 lg:col-span-4"><span class="label flex items-center justify-between"><span>GSTIN</span><span class="text-[11px] text-muted-foreground">15 characters, like 24ABCDE1234F1Z5</span></span><Input name="gstin" maxlength={15} pattern={patterns.gstin} title="15 characters, like 24ABCDE1234F1Z5" oninput={upper} value={party.gstin} placeholder="24ABCDE1234F1Z5"/></label>
    </div>
   </section>

   <section class="form-card border-border/80 shadow-xs">
    <div class="form-card-head flex items-center justify-between pb-1">
     <h3><Scale class="text-primary size-4"/>Opening balance · {recordMetal.toLowerCase()}</h3>
     {@render metalBadge()}
    </div>
    <p class="text-muted-foreground text-xs -mt-1">Use minus when you owe them. Each metal keeps its own amount{imit?'':' and fine'}.</p>
    <div class="grid gap-3 pt-1">
     <label class="field"><span class="label">Opening amount (₹) · {recordMetal.toLowerCase()}</span><Input name="openingPaise" type="number" step="0.01" value={amountOf(start,recordMetal,true)/100} placeholder="0.00"/></label>
     {#if !imit}<label class="field"><span class="label">Opening fine {recordMetal.toLowerCase()} ({wUnit})</span><Input name={recordMetal==='Silver'?'openingFineSilverMg':recordMetal==='Gold'?'openingFineGoldMg':'openingFine'} type="number" step={unitStep(wUnit)} value={toUnit(fineOf(start,recordMetal,true),wUnit)} placeholder="0.000"/></label>{/if}
    </div>
   </section>

   <section class="form-card border-border/80 shadow-xs">
    <div class="form-card-head flex items-center justify-between pb-1">
     <h3><ShieldCheck class="text-primary size-4"/>{limitsTitle({partyType})}</h3>
     <span class="rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground">Risk Guard</span>
    </div>
    <p class="text-muted-foreground text-xs -mt-1">Blank or 0 is no limit. Bills warn as soon as they would pass one; they can still be saved. {imit?'':`Fine limits are ${recordMetal.toLowerCase()}'s own; the amount limits cover every metal.`}</p>
    <!-- A customer has credit limits, a vendor debit limits, both the two. A side not shown is not sent, so what is saved there stays. -->
    <div class={['grid gap-3 pt-1',partyType==='both'&&'sm:grid-cols-2']}>
     {#if partyType!=='vendor'}<div class="grid gap-3 rounded-md border border-emerald-600/25 bg-emerald-500/5 p-3">
      <span class="text-xs font-semibold tracking-wide text-emerald-800 uppercase">Credit · they may owe you</span>
      <label class="field"><span class="label">Credit limit (₹)</span><Input name="creditLimitPaise" type="number" min="0" step="0.01" value={start.creditLimitPaise?start.creditLimitPaise/100:undefined} placeholder="No limit"/></label>
      {#if !imit}<label class="field"><span class="label">Credit fine {recordMetal.toLowerCase()} ({wUnit})</span><Input name="creditFineMg" type="number" min="0" step={unitStep(wUnit)} value={start.creditFineMg?.[recordMetal]?toUnit(start.creditFineMg[recordMetal],wUnit):undefined} placeholder="No limit"/></label>{/if}
     </div>{/if}
     {#if partyType!=='customer'}<div class="grid gap-3 rounded-md border border-amber-600/25 bg-amber-500/5 p-3">
      <span class="text-xs font-semibold tracking-wide text-amber-800 uppercase">Debit · you may owe them</span>
      <label class="field"><span class="label">Debit limit (₹)</span><Input name="debitLimitPaise" type="number" min="0" step="0.01" value={start.debitLimitPaise?start.debitLimitPaise/100:undefined} placeholder="No limit"/></label>
      {#if !imit}<label class="field"><span class="label">Debit fine {recordMetal.toLowerCase()} ({wUnit})</span><Input name="debitFineMg" type="number" min="0" step={unitStep(wUnit)} value={start.debitFineMg?.[recordMetal]?toUnit(start.debitFineMg[recordMetal],wUnit):undefined} placeholder="No limit"/></label>{/if}
     </div>{/if}
    </div>
   </section>

   <section class="form-card md:col-span-2 border-border/80 shadow-xs">
    {@render head(StickyNote,'Business details / Notes','Additional internal remarks, references, or preferences for this customer.')}
    <Textarea name="notes" aria-label="Business details" maxlength={2000} rows={3} value={start.notes} placeholder="Notes, special instructions, or partner references…"/>
   </section>
  </div>
 {:else if kind==='products'}
  <div class="grid gap-4 md:grid-cols-2">
   <section class="form-card md:col-span-2">{@render head(Gem,'Product',`A ${recordMetal.toLowerCase()} product. Each word of a name starts with a capital letter.`)}
    <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
     <label class="field sm:col-span-2 lg:col-span-1"><span class="label">Product name</span><Input name="name" required minlength={2} maxlength={160} value={start.name} oninput={title} placeholder="Silver Payal Chain"/></label>
     <div class="field"><span class="label">Category</span><div class="flex items-center gap-2"><div class="min-w-0 flex-1"><Combobox label="Category" placeholder="Search or type a new category…" options={[{value:'',label:'No category',text:'none no category'},...categories.map(c=>({value:c,label:c,hint:store?.categories.includes(c)?undefined:newCats.includes(c)?'new':'no longer listed',text:c}))]} free={t=>{const name=t.replace(/\s+/g,' ').trim().slice(0,80);if(!name)return;if(!newCats.includes(name))newCats.push(name);productCategory=name}} bind:value={productCategory}/></div>{#if productCategory&&newCats.includes(productCategory)&&!store?.categories.some(c=>c.toLowerCase()===productCategory.toLowerCase())}<input type="color" class="size-9 shrink-0 cursor-pointer rounded-md border bg-transparent p-1" aria-label="New category color" title="Choose color for new category" value={newCatColors[productCategory]||'#2563eb'} oninput={e=>newCatColors[productCategory]=e.currentTarget.value}/>{/if}</div><input type="hidden" name="category" value={productCategory}/></div>
     <label class="field"><span class="label">QR code or barcode (blank = product code)</span><Input name="qrCode" maxlength={100} value={start.qrCode} title="The code its QR label holds; a barcode already on the product (EAN, UPC) can go here, so scanning it finds the product"/></label>
     <label class="field"><span class="label">HSN code</span><Input name="hsn" maxlength={8} pattern={patterns.hsn} inputmode="numeric" title="4–8 digits" bind:value={prodHsn} placeholder={gstInd.hsn||'7113'}/></label>
     <label class="field"><span class="label">Tax slab (%){#if prodByPrice&&gstSet.priceSlab}<span class="text-muted-foreground font-normal">&nbsp;· bills take it by price</span>{/if}</span><Input name="taxBps" type="number" min="0" max="100" step="0.01" required bind:value={prodTax}/></label>
     {#if gstInd.rates.length||gstSet.priceSlab}<div class="field sm:col-span-2 lg:col-span-3">
      {#if gstInd.rates.length}<span class="label">Common GST for {gstInd.name.toLowerCase()}: pick one to fill the HSN and slab</span>
       <div class="flex flex-wrap gap-1.5">{#each gstInd.rates as g (g.label)}<button type="button" class={['rounded-full border px-2.5 py-0.5 text-xs hover:bg-muted',prodHsn===g.hsn&&Math.round((prodTax??0)*100)===g.taxBps&&'border-black bg-black text-white hover:bg-black']} title={`HSN/SAC ${g.hsn}`} onclick={()=>{prodHsn=g.hsn;prodTax=g.taxBps/100}}>{g.label} · {g.taxBps/100}%</button>{/each}</div>{/if}
      {#if gstSet.priceSlab}<label class="mt-1 flex items-start gap-2 text-sm"><Checkbox class="mt-0.5" bind:checked={prodByPrice}/><span><span class="font-medium">Taxed by price</span><span class="label block text-xs">{slabLabel(gstSet.priceSlab)}: each bill line takes the slab by what one {gstInd.piece.replace(/s$/,'')} comes to, not the slab above.</span></span></label>{/if}
     </div>{/if}
     <label class="field sm:col-span-2 lg:col-span-1"><span class="label flex items-center justify-between"><span>Mobile / Phone (contact / call)</span><span class="text-[11px] text-muted-foreground">AnnexOne sync</span></span><div class="relative"><Input name="phones" type="tel" inputmode="tel" autocomplete="tel" maxlength={300} value={start.phones.join(', ')} placeholder="+91 98765 43210"/><Phone class="text-muted-foreground pointer-events-none absolute right-2.5 top-1/2 size-4 -translate-y-1/2 opacity-40"/></div></label>
    </div>
   </section>
   <section class="form-card">{@render head(Percent,imit?'Rates':'Rates and wastage','Type a rate per gram or per kg; it is kept per gram.')}
    <div class="grid-form">
     <RateInput label="Sale rate (₹)" name="saleRatePaise" min="0" places={2} value={start.saleRatePaise/100}/>
     <RateInput label="Purchase rate (₹)" name="purchaseRatePaise" min="0" places={2} value={start.purchaseRatePaise/100}/>
     {#if !imit}<label class="field"><span class="label">Sale wastage (%)</span><Input name="saleWastageBps" type="number" min="0" max="100" step="0.01" value={start.saleWastageBps/100}/></label>
     <label class="field"><span class="label">Purchase wastage (%)</span><Input name="purchaseWastageBps" type="number" min="0" max="100" step="0.01" value={start.purchaseWastageBps/100}/></label>{/if}
    </div>
    {#if store&&categoryPrice(store.categoryPrices,productCategory)}<p class="label mt-2">Left at 0, the purchase rate counts as {money(categoryPrice(store.categoryPrices,productCategory))}, the default price of {productCategory}.</p>{/if}
   </section>
   <section class="form-card">{@render head(Package,editing?'Stock':'Opening stock',imit?`${recordMetal} has no purity: stock is a weight and a number of pieces.${editing?' A change needs a reason, kept in the activity log; racks holding more than the new stock give up the difference.':''}`:editing?'One line per purity. A changed weight needs a reason, kept in the activity log; racks holding more than the new stock give up the difference.':'One line per purity.')}
    {#if imit}{const row=$derived(stockRows[0])}{#if row}<div class="grid grid-cols-2 gap-2"><label class="field"><span class="label flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5"><span>Weight ({wUnit})</span>{#if scaleWeight!==null}<button type="button" class="ml-1 inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.2 text-[11px] font-medium text-amber-700 hover:bg-amber-500/20" onclick={()=>{scaleTarget={kind:'stock',index:0};applyScaleWeight()}} title="Scale: {scaleWeight} g. Click or press F9 to insert"><Scale class="size-3"/>Scale: {scaleWeight}g (F9)</button>{/if}</span><Input aria-label={`Weight (${wUnit})`} type="number" min="0" step={unitStep(wUnit)} placeholder={`Weight ${wUnit}`} bind:value={row.weight} onfocus={() => (scaleTarget = { kind: 'stock', index: 0 })}/></label><label class="field"><span class="label">Pieces</span><Input aria-label="Pieces" type="number" min="0" step="1" placeholder="Pieces" bind:value={row.pieces} onfocus={() => (scaleTarget = { kind: 'stock', index: 0 })}/></label></div>{/if}
    {:else}<div class="grid gap-2">
     {#each stockRows as row,i}{const goes=$derived(rangesFor(row.touch))}<div class="grid grid-cols-[1fr_1fr_auto] gap-2"><Input aria-label="Purity (%)" type="number" min="0.01" max="100" step="0.01" placeholder="Purity %" bind:value={row.touch}/><Input aria-label={`Weight (${wUnit})`} type="number" min={editing?0:unitStep(wUnit)} step={unitStep(wUnit)} placeholder={`Weight ${wUnit}`} bind:value={row.weight} onfocus={() => (scaleTarget = { kind: 'stock', index: i })}/><Button type="button" variant="ghost" size="icon" aria-label="Remove stock line" onclick={()=>stockRows.splice(i,1)}><Trash2/></Button>{#if goes.length}<span class="label col-span-3 -mt-1">Counts in {goes.map(g=>g.name).join(', ')}</span>{/if}{#if scaleWeight!==null}<div class="col-span-3 -mt-1 flex justify-end"><button type="button" class="inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.5 text-[11px] font-medium text-amber-700 hover:bg-amber-500/20" onclick={()=>{scaleTarget={kind:'stock',index:i};applyScaleWeight()}} title="Scale: {scaleWeight} g. Click or press F9 to insert"><Scale class="size-3"/>Use scale: {scaleWeight} g (F9)</button></div>{/if}</div>{/each}
     <Button type="button" variant="outline" size="sm" class="justify-self-start" onclick={()=>stockRows.push({})}><Plus data-icon="inline-start"/>Add purity</Button>
    </div>{/if}
    {#if editing}<p class="label tabular-nums">Total {qtyLabel(stockLines.reduce((s,x)=>s+x.weightMg,0),piecesOf(stockLines))}, was {qtyLabel(stockTotal(start),piecesOf(start.stocks))}</p>
     {#if stockMoves.length}<label class="field"><span class="label">Reason for the stock change</span><Input required minlength={3} maxlength={500} placeholder="e.g. Counted on the scale" bind:value={stockReason}/></label>{/if}{/if}
    <label class="field"><span class="label">Minimum stock ({wUnit}, 0 = no alert)</span><Input name="minStockMg" type="number" min="0" step={unitStep(wUnit)} value={toUnit(start.minStockMg,wUnit)}/></label>
    <!-- Product auto-remove (Settings → Racks): this product's own weight; blank uses the default there. -->
    <label class="field"><span class="label">Auto-remove a stock line at or under ({wUnit}), blank uses Settings</span><Input name="clearMg" type="number" min="0" step={unitStep(wUnit)} value={start.clearMg?toUnit(start.clearMg,wUnit):undefined} placeholder={settingsOf(company).productClearMg?String(toUnit(settingsOf(company).productClearMg!,wUnit)):'Off'}/></label>
   </section>
   {#if editing}<section class="form-card md:col-span-2">{@render head(Layers,'Range groups','The groups this product is in and the stock each counts. Make and change groups under Products → Range groups.')}
    {#each ownRanges as g (g.id)}{const inside=$derived(stockRows.filter(s=>(s.touch||imit)&&inGroupRange(company.rangeGroups??[],g,Math.round((s.touch||0)*100))))}<div class="flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-2">
     <span class="min-w-0"><span class="block font-medium">{groupPath(company.rangeGroups??[],g)}</span><span class="label tabular-nums">{imit?'Whole stock':groupRangeLabel(company.rangeGroups??[],g)}{g.minStockMg?` · group minimum ${grams(g.minStockMg)}`:''}</span></span>
     <span class="text-right tabular-nums"><span class="block">{grams(inside.reduce((s,x)=>s+fromUnit(x.weight,wUnit),0))} of this product</span>{#if !imit}<span class="label">{inside.map(s=>`${s.touch}%`).join(', ')||'No purity it counts'}</span>{/if}</span>
    </div>{:else}<p class="label">Not in a group. Tick it in a group under Products → Range groups, such as Chain or Chain 50–60.</p>{/each}
   </section>{/if}
   <section class="form-card">{@render head(Images,'Images','Up to 8.')}
    <div class="flex flex-wrap gap-2">
     {#each images as image,i (image)}<div class="relative"><button type="button" class="block cursor-zoom-in rounded" aria-label={`See product image ${i+1} full size`} onclick={()=>viewImages(images,i,'Product photos')}><img loading="lazy" decoding="async" src={imageSrc(image)} alt={`Product image ${i+1}`} class="size-20 rounded border object-cover"/></button><button type="button" class="absolute -top-2 -right-2 rounded-full border bg-white p-0.5" aria-label={`Remove image ${i+1}`} onclick={()=>images.splice(i,1)}><X class="size-3"/></button></div>{/each}
     {#if images.length<8}<label class="text-muted-foreground grid size-20 cursor-pointer place-items-center rounded border border-dashed hover:bg-muted"><ImagePlus class="size-5"/><span class="sr-only">Add images</span><input type="file" accept="image/*" multiple class="sr-only" onchange={upload} disabled={uploading}/></label>{/if}
    </div>{#if uploading}<span class="label tabular-nums" aria-live="polite">Uploading {Math.min(upDone+1,upAll)} of {upAll}…</span>{/if}
   </section>
   <!-- Weight ranges are set on Generate code (ProductLabels.svelte), where the barcode pieces they group are made; the
   product form keeps the ones it has as they are. -->
   <section class="form-card md:col-span-2">{@render head(Store,'Retail price','What a retail bill starts a line of this product with: wastage on the purity, and labour a gram or a piece, or a fixed price a piece. Statistics counts retail profit against the purchase rate and wastage.')}<RetailPriceEditor bind:value={retailForm} {imit}/>
   </section>
   <section class="form-card">{@render head(StickyNote,'Product details')}<Textarea name="notes" aria-label="Product details" maxlength={2000} rows={3} value={start.notes}/></section>
   <section class="form-card md:col-span-2">{@render head(Store,'Catalog','Where buyers see this product. Many at once: Products → Change catalog.')}
    <div class="grid gap-2">
     <label class="flex items-start gap-2.5 rounded-lg border p-3"><Checkbox class="mt-1" bind:checked={sellLinks}/><span><span class="font-medium">Public product</span><span class="label block">Shopping links' sites list it, with its photos, and price it by the site's own rules. Untick to keep it off every site.</span></span></label>
    </div>
   </section>
  </div>
 {:else if kind==='racks'}
  <section class="form-card">
   {#if !editing}<ToggleGroup.Root type="single" variant="outline" size="sm" value={rackMany?'many':'one'} onValueChange={v=>{if(v)rackMany=v==='many'}} aria-label="How many racks">{#each [['one','One rack'],['many','Several racks']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{/if}
   {#if rackMany&&!editing}
    <div class="grid gap-4 sm:grid-cols-3">
     <label class="field"><span class="label">Name prefix</span><Input maxlength={40} bind:value={rackPrefix} oninput={title} placeholder="A-"/></label>
     <label class="field"><span class="label">From number</span><Input type="number" min="0" step="1" bind:value={rackFrom}/></label>
     <label class="field"><span class="label">To number</span><Input type="number" min="0" step="1" bind:value={rackTo}/></label>
    </div>
    <p class="rounded-md bg-muted px-3 py-2">{rackNames.length?`Creates ${rackNames.length} empty rack${rackNames.length>1?'s':''}: ${rackNames.slice(0,3).join(', ')}${rackNames.length>3?` … ${rackNames.at(-1)}`:''}. Each gets its own code and QR code.`:'Enter numbers from low to high, up to 100 racks at a time.'}</p>
   {:else}
    <div class="grid-form">
     <label class="field"><span class="label">Rack name</span><Input name="name" required minlength={2} maxlength={160} value={start.name} placeholder="e.g. A-01" oninput={title}/></label>
     <label class="field"><span class="label">QR code (blank = rack code)</span><Input name="qrCode" maxlength={100} value={start.qrCode}/></label>
     <label class="field"><span class="label">Rack group (Shop / Front Counter puts a group inside a group)</span><Input name="group" maxlength={240} list="rack-groups" value={start.group} oninput={title} placeholder="e.g. Front Counter"/></label>
     <datalist id="rack-groups">{#each groupNames as g}<option value={g}></option>{/each}</datalist>
     <label class="field"><span class="label">Low at ({wUnit}), blank uses the default in Settings</span><Input name="minStockMg" type="number" min="0" step={unitStep(wUnit)} value={start.minStockMg?toUnit(start.minStockMg,wUnit):undefined} placeholder={settingsOf(company).rackLowMg?String(toUnit(settingsOf(company).rackLowMg,wUnit)):'No alert'}/></label>
     <label class="field"><span class="label">Box / Rack weight ({wUnit}, optional)</span><Input type="number" min="0" step={unitStep(wUnit)} bind:value={boxWeight} placeholder="Empty box weight"/></label>
    </div>
    <div class="grid gap-1.5"><span class="label">This rack counts</span>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={rackQty} onValueChange={v=>{if(v)rackQty=v as typeof rackQty}} aria-label="This rack counts">{#each Object.entries(rackQtyLabels) as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
     <span class="label">{imit?'Weight and pieces are both stock.':counts.pieces?`Pieces are counted on the rack only: ${recordMetal.toLowerCase()} stock is weight at a purity${counts.weight?'':', so a rack of pieces alone moves no stock'}.`:'Weight at a purity, as product stock is.'}{editing?' A rack that holds weight or pieces cannot stop counting them: take them off first.':''}</span>
    </div>
    <label class="flex items-start gap-2"><Checkbox class="mt-0.5" bind:checked={isBox} onCheckedChange={v=>{if(v)isTemp=false}}/><span>This is a box<span class="label block">Scan or pick the box on a sales bill and every line in it comes onto the bill with its rate. Once a bill sells everything in it, the box is removed; editing or deleting that bill brings it back.</span></span></label>
    <label class="flex items-start gap-2"><Checkbox class="mt-0.5" bind:checked={isTemp} disabled={isBox}/><span>Temporary rack<span class="label block">Holds extra stock that refills your other racks. When a rack sells down a product this rack also holds at the same or nearest purity (within the range in Settings → Racks), Racks suggests moving it here to there; product stock stays the same.</span></span></label>
    <fieldset class="grid gap-2"><legend class="label mb-1.5">Products kept on this rack: search by name, code or scan a barcode</legend>
     <!-- An imitation metal has no range groups, so its rack lines list one by one: product, weight and pieces. -->
     <Tabs.Root bind:value={rackView} class="grid gap-3">
     {#if !imit&&counts.weight}<Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Rack lines">
      {#each [['single','Single'],['group','Group wise']] as [value,label] (value)}<Tabs.Trigger {value} type="button" class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{label}</Tabs.Trigger>{/each}
     </Tabs.List>{/if}
     <Tabs.Content value="single" class="grid gap-2">{#if rackView==='single'}
     {#each rackRows as row,i}{const p=$derived(products.find(x=>x.id===row.productId))}<div class={['grid gap-2',[Number(!imit),Number(counts.weight),Number(counts.pieces)].reduce((a,b)=>a+b,0)===3?'sm:grid-cols-[1fr_7rem_7rem_7rem_auto]':'sm:grid-cols-[1fr_8rem_8rem_auto]']}>
      {#if imit}<Combobox label={`Rack product ${i+1}`} placeholder="Product name, code or barcode" options={rackOptions} search={productSearch} loading={lists?.waiting('products')} partial={!!lists&&!lists.whole('products')} rank={wanted} typed={nameOnRack(row.productId)} bind:value={row.productId}/>
      {:else}<Combobox label={`Rack product ${i+1}`} placeholder="Product name, code or barcode" options={rackOptions} search={productSearch} loading={lists?.waiting('products')} partial={!!lists&&!lists.whole('products')} rank={wanted} typed={nameOnRack(row.productId)} bind:value={row.productId} onchange={id=>{const s=products.find(x=>x.id===id)?.stocks[0];if(!row.touch&&s)row.touch=s.touchBps/100}}/>
      <Input aria-label="Purity (%)" type="number" min="0.01" max="100" step="0.01" placeholder="Purity %" list={`rack-touch-${i}`} bind:value={row.touch}/>
      <datalist id={`rack-touch-${i}`}>{#each p?.stocks??[] as s}<option value={s.touchBps/100}>{grams(s.weightMg)} in stock</option>{/each}</datalist>{/if}
      {#if counts.weight}<Input aria-label={`Weight (${wUnit})`} type="number" min={counts.pieces?0:unitStep(wUnit)} step={unitStep(wUnit)} placeholder={imit&&p?.stocks[0]?`Weight ${wUnit} · ${grams(p.stocks[0].weightMg)} in stock`:`Weight ${wUnit}`} bind:value={row.weight} onfocus={() => (scaleTarget = { kind: 'rack', index: i })}/>{/if}
      {#if counts.pieces}<Input aria-label="Pieces" type="number" min="0" step="1" placeholder={imit&&p?.stocks[0]?.pieces?`Pieces · ${p.stocks[0].pieces} in stock`:'Pieces'} bind:value={row.pieces} onfocus={() => (scaleTarget = { kind: 'rack', index: i })}/>{/if}
      <Button type="button" variant="ghost" size="icon" aria-label="Remove rack line" onclick={()=>rackRows.splice(i,1)}><Trash2/></Button>
     </div>{/each}
     {/if}</Tabs.Content>
     <Tabs.Content value="group" class="grid gap-2">{#if rackView==='group'}
     {#each rackByGroup as g (g.productId+(g.group?.id??''))}{const p=$derived(products.find(x=>x.id===g.productId))}<div class="grid gap-1.5 rounded-md border p-3">
      <div class="flex flex-wrap items-baseline justify-between gap-2"><span><strong>{p?.name}</strong> · {g.group?groupPath(company.rangeGroups??[],g.group):'No group'}</span><span class="label tabular-nums">{g.group?`${groupRangeLabel(company.rangeGroups??[],g.group)} · `:''}{grams(g.lines.reduce((s,x)=>s+fromUnit(x.weight,wUnit),0))}</span></div>
      <div class="flex flex-wrap gap-2">{#each g.lines as s}<label class="flex items-center gap-1.5"><span class="label tabular-nums">{s.touch}%</span><Input class="w-28" aria-label={`${p?.name} at ${s.touch}% (${wUnit})`} type="number" min={unitStep(wUnit)} step={unitStep(wUnit)} bind:value={s.weight}/></label>{/each}</div>
     </div>{:else}<p class="label">Add a product under Single; it shows here under its range groups.</p>{/each}
     {/if}</Tabs.Content>
     </Tabs.Root>
     <div class="flex flex-wrap items-center justify-between gap-2"><Button type="button" variant="outline" size="sm" onclick={()=>{rackView='single';rackRows.push({productId:''})}}><Plus data-icon="inline-start"/>Add product</Button><span class="tabular-nums">Rack {counts.pieces?'holds':'weight'} <strong>{qtyLabel(rackTotal,rackPieces)}</strong></span></div>
    </fieldset>
    <label class="flex items-start gap-2"><Checkbox class="mt-0.5" bind:checked={keepStock}/><span>Only record what sits on this rack<span class="label block">{keepStock?'Product stock stays as it is, for stock already counted there.':imit?'Weight and pieces added here go into the product’s stock; those removed, or a changed product, come off it.':counts.weight?'Weight added here goes into the product’s stock; weight removed, or a changed product or purity, comes off it.':'Pieces are counted on this rack only; product stock stays as it is.'}</span></span></label>
    <label class="field"><span class="label">Notes</span><Textarea name="notes" maxlength={2000} rows={2} value={start.notes}/></label>
   {/if}
  </section>
 {:else if kind==='commodities'}
  <section class="form-card">
   {#if !start.paymentId&&!(editing&&isCheck)}<input type="hidden" name="direction" value={metalDir}/><ToggleGroup.Root type="single" variant="outline" size="sm" value={metalDir} onValueChange={v=>{if(v)metalDir=v as typeof metalDir}} aria-label="Add, remove or check metal">{#each [['in',`Add ${recordMetal.toLowerCase()} to stock`],['out',`Remove ${recordMetal.toLowerCase()} from stock`],...(editing?[]:[['check','Stock check']])] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{/if}
   <div class="grid-form">
    {#if !isCheck}<label class="field"><span class="label">Name</span><Input name="name" required minlength={2} maxlength={160} value={start.name} oninput={title} placeholder="e.g. Fine Bar From Refinery"/></label>{/if}
    <label class="field"><span class="label">{isCheck?`Physical fine ${recordMetal.toLowerCase()} weighed (${wUnit})`:start.paymentId?`Fine ${recordMetal.toLowerCase()} (${wUnit})`:`${recordMetal} weight (${wUnit})`}</span><Input name="weightMg" type="number" min={isCheck?0:unitStep(wUnit)} max={wUnit==='kg'?100000:100000000} step={unitStep(wUnit)} required disabled={!!start.paymentId} bind:value={metalWeight}/></label>
    {#if !isCheck&&!start.paymentId}<label class="field"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" inputmode="decimal" placeholder="100" aria-label="Purity in percent, 100 when blank" bind:value={metalPurity}/></label>
     {@render worked(`Fine ${recordMetal.toLowerCase()} (${wUnit})`,grams(metalFineMg))}{/if}
    <label class="field"><span class="label">Date</span><Input name="date" type="date" bind:value={metalDate} required/></label>
   </div>
   {#if isCheck}<dl class="grid gap-1.5 rounded-md bg-muted px-3 py-2.5">
    <div class="sum-row"><dt>Physical stock</dt><dd>{metalWeight===undefined?'—':grams(fromUnit(metalWeight,wUnit))}</dd></div>
    <div class="sum-row"><dt>Computer stock on {dateLabel(metalDate)}</dt><dd>{bookIn?grams(bookMg):'Reading…'}</dd></div>
    <div class="sum-row font-semibold"><dt>Difference</dt><dd>{metalWeight===undefined||!bookIn?'—':signedGrams(fromUnit(metalWeight,wUnit)-bookMg)}</dd></div>
   </dl>{/if}
   <label class="field"><span class="label">Notes</span><Textarea name="notes" maxlength={2000} rows={2} value={start.notes}/></label>
   <p class="label">{isCheck?'A stock check records the weight, the computer stock and the difference, and they show in the metal stock statement. It does not change metal stock: to correct it, add or remove an entry.':start.paymentId?'This entry follows its fine payment: edit the payment to change the weight.':editing?'A new weight or direction moves metal stock by the difference. Metal stock cannot go below zero.':'Metal stock cannot go below zero. Fine payments add and remove their own entries.'}</p>
  </section>
 {:else if isDocument}
  <!-- The summary sits beside the bill from 1280px; narrower, beside the sidebar, it would squeeze the lines, so it goes below. Grids
       inside size by this column (@container), not by the screen. -->
  <div class="grid gap-4 xl:grid-cols-[minmax(0,1fr)_19rem] xl:items-start">
   <div class="@container grid min-w-0 gap-4">
    <section class="form-card">{@render head(ReceiptText,kind==='invoices'||kind==='retail'?'Bill':kind==='orders'?'Order':'Estimate')}
     {#if kind==='orders'}
      <!-- A purchase order goes to a supplier; one on AnnexOne gets it on its AES page. Invoicing it makes a purchase invoice. -->
      <div class="field"><span class="label">Type</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={invType} onValueChange={v=>{if(v)invType=v as typeof invType}} aria-label="Order type">{#each [['sales','Customer order'],['purchase','Purchase order']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
     {/if}
     {#if kind==='invoices'||kind==='estimates'}
      <div class="grid gap-3 @md:grid-cols-[minmax(0,1fr)_auto]">
       <div class="field"><span class="label">Type</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={invType} onValueChange={v=>{if(v)invType=v as typeof invType}} aria-label={kind==='estimates'?'Estimate type':'Invoice type'}>{#each Object.entries(invoiceTypes).filter(([v])=>kind==='estimates'?v!=='retail':(v!=='retail'||(start.type==='retail'&&!imit))) as [value,label] (value)}<ToggleGroup.Item {value} disabled={lines.length>0&&(value==='retail')!==isRetail} title={lines.length&&(value==='retail')!==isRetail?'Remove the lines to change this':undefined}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
       <div class="field"><span class="label">Tax</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={String(noTax)} onValueChange={v=>{if(v)noTax=v==='true'}} aria-label="Tax">{#each [['false','With tax'],['true','Without tax']] as [value,label] (value)}<ToggleGroup.Item {value} disabled={(lines.length>0&&!isRetail&&(value==='true')!==noTax)||(gstFree&&value==='false')} title={gstFree&&value==='false'?gstNote:lines.length&&!isRetail&&(value==='true')!==noTax?'Remove the lines to change this':undefined}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
       {#if gstFree}<span class="label @md:col-span-2">{gstNote}</span>{/if}
      </div>
     {/if}
     {#if kind==='retail'}<div class="field"><span class="label">Tax</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={String(noTax)} onValueChange={v=>{if(v)noTax=v==='true'}} aria-label="Tax">{#each [['false','With tax'],['true','Without tax']] as [value,label] (value)}<ToggleGroup.Item {value} disabled={gstFree&&value==='false'} title={gstFree&&value==='false'?gstNote:undefined}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root><span class="label">{gstFree?gstNote:`New retail bills start ${settingsOf(company).retailNoTax?'without':'with'} tax: Settings → Metal and weights → Retail bills.`}</span></div>{/if}
     {#if kind==='orders'}<label class="field"><span class="label">Order title (optional)</span><Input name="name" minlength={2} maxlength={160} value={start.name} oninput={title} placeholder="e.g. Wedding Set For Priya"/></label>{/if}
     {#if kind!=='retail'}<div class="field"><span class="label">{isVendor?'Supplier':isRetail?'Saved customer (optional)':'Customer'}: search by name, business, phone or code</span><Combobox label={isVendor?'Supplier':'Customer'} placeholder="Start typing a name or phone" options={customerOptions} search={customerSearch} loading={lists?.waiting('customers')} partial={!!lists&&!lists.whole('customers')} bind:value={customerId} onchange={()=>shopper=fromCustomer(customer)}/></div>{/if}
     {#if isRetail}
      <div class="grid gap-3 @md:grid-cols-2">
       <label class="field"><span class="label">{kind==='retail'?'Buyer name *':'Name *'}</span>{#if kind==='retail'}<BuyerField maxlength={160} {buyers} onpick={pickBuyer} oninput={title} bind:value={shopper.name} placeholder={buyers.length?'Type to find an earlier buyer':'e.g. Ramesh Patel'}/>{:else}<Input maxlength={160} readonly={!!customer} oninput={title} bind:value={shopper.name} placeholder="e.g. Ramesh Patel"/>{/if}</label>
       <label class="field"><span class="label flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5"><span>Mobile numbers *</span><span class="text-[11px] text-muted-foreground">Multiple supported</span></span>{#if kind==='retail'}<BuyerField type="tel" inputmode="tel" required maxlength={300} {buyers} onpick={pickBuyer} oninput={phonesTyped} placeholder="+91 98765 43210, +91 98765 43211" bind:value={shopper.phones}/>{:else}<Input type="tel" inputmode="tel" autocomplete="tel" required={!customer} maxlength={300} readonly={!!customer} placeholder="+91 98765 43210, +91 98765 43211" bind:value={shopper.phones}/>{/if}{#if fromContacts&&!customer}<FromContacts tab={kind==='retail'?'all':'new'} form={{...shopper}} onfill={f=>shopper={...shopper,...f}}/>{/if}</label>
       {#if kind!=='retail'}<label class="field @md:col-span-2"><span class="label">Business name</span><Input maxlength={160} readonly={!!customer} oninput={title} bind:value={shopper.businessName} placeholder="Optional"/></label>{/if}
       <label class="field"><span class="label">City</span><Input maxlength={80} readonly={!!customer} oninput={title} bind:value={shopper.city} placeholder="e.g. Rajkot" list={kind==='retail'&&cities.length?'retail-cities':undefined}/></label>
       <div class="field"><span class="label">State</span>{#if customer}<Input readonly value={shopper.state}/>{:else}<StatePicker bind:value={shopper.state}/>{/if}</div>
      </div>
      {#if kind==='retail'&&cities.length}<datalist id="retail-cities">{#each cities as c (c)}<option value={c}></option>{/each}</datalist>{/if}
      {#if customer}<Button variant="link" size="sm" class="h-auto p-0 text-current underline label justify-self-start" onclick={()=>{customerId='';shopper=fromCustomer()}}>New customer instead</Button>{/if}
     {:else if customer&&extras.customer}{@render partyFacts(customer)}{/if}
     <div class="grid-form"><label class="field"><span class="label">Date</span><Input name="date" type="date" value={start.date} required/></label>{#if !isRetail}<label class="field"><span class="label">{kind==='estimates'?'Valid until':kind==='orders'?'Delivery due':'Due date'}</span><Input name="dueDate" type="date" value={start.dueDate}/></label>{/if}
      {#if kind==='orders'&&hasFeature('reminders')}<label class="flex items-start gap-2 self-end pb-2 text-sm"><Checkbox name="remind" class="mt-0.5" checked={!!start.remind}/><span><span class="font-medium">Remind me on the delivery date</span><span class="label block">Annex Reminder keeps it in step with this order and closes it once the order is completed, invoiced or cancelled.</span></span></label>{/if}</div>
    </section>
    <!-- Enter inside line entry must not submit the whole document. -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <section class={['form-card',editIndex>=0&&'border-black']} role="group" aria-label={editIndex>=0?'Edit a line':'Add a line'} onkeydown={lineKey}>
     <div class="flex flex-wrap items-start justify-between gap-3"><div class="min-w-52 flex-1">{@render head(editIndex>=0?Pencil:ScanLine,editIndex>=0?`Edit line ${editIndex+1}`:entry==='full'?'Add a line':'Add a product',editIndex>=0?'Change its values, then Update line (or Enter).':`Search or scan a ${recordMetal.toLowerCase()} product. Enter adds the line.`)}</div>{#if extras.scan}<ScanPanel target="doc" label={`${kind==='invoices'?(invoiceTypes[invType]||'Sales').toLowerCase()+' invoice':kindLabels[kind].one.toLowerCase()}${editing?' '+start.code:''} · ${recordMetal}`} records={scannable} read={readCode} metal={recordMetal} {onscan} bind:pairing/>{/if}</div>
     {#if boxNote}<p class="rounded-md bg-muted px-3 py-2">{boxNote} <Button variant="link" size="sm" class="h-auto p-0 text-current underline" onclick={()=>boxNote=''}>hide</Button></p>{/if}
     {#if scanQueue.length||nextRack}<p class="label flex flex-wrap gap-x-4">{#if nextRack}<span>New lines go on rack <strong>{racks.find(r=>r.id===nextRack)?.name}</strong> · <Button variant="link" size="sm" class="h-auto p-0 text-current underline" onclick={()=>{nextRack='';lineRack=''}}>clear</Button></span>{/if}{#if scanQueue.length}<span>Waiting: {scanQueue.map(q=>products.find(p=>p.id===q.productId)?.name).join(', ')} · <Button variant="link" size="sm" class="h-auto p-0 text-current underline" onclick={()=>scanQueue=[]}>clear</Button></span>{/if}</p>{/if}
     <datalist id="line-touches">{#each finishedHere as s}<option value={s.touchBps/100}>{grams(s.weightMg)} in stock</option>{/each}</datalist>
     {#if entry==='tax'}
      <div class="grid grid-cols-2 gap-3 @lg:grid-cols-3 @2xl:grid-cols-5">
       {@render productField()}
       <label class="field"><span class="label">HSN code</span><Input maxlength={8} inputmode="numeric" pattern={patterns.hsn} title="4–8 digits" bind:value={lineHsn}/></label>
       {#if byPiece}<label class="field"><span class="label">Pieces</span><Input type="number" min="1" step="1" bind:value={linePieces} bind:ref={weightEl} onfocus={() => (scaleTarget = { kind: 'doc' })}/></label>
       {:else}<label class="field"><span class="label flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5"><span>{bagTotalDisplay>0&&!imit?'Gross (g)':'Qty (g)'}</span>{#if scaleWeight!==null}<button type="button" class="ml-1 inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.2 text-[11px] font-medium text-amber-700 hover:bg-amber-500/20" onclick={applyScaleWeight} title="Scale: {scaleWeight} g. Click or press F9 to insert"><Scale class="size-3"/>Scale: {scaleWeight}g (F9)</button>{/if}</span><Input type="number" min="0.001" step="0.001" bind:value={lineWeight} bind:ref={weightEl} onfocus={() => (scaleTarget = { kind: 'doc' })}/></label>{/if}
       {#if !imit&&!byPiece&&(bagsOpen||bagTotalDisplay>0)}
        <label class="field"><span class="label">Bag (g)</span><Input type="number" min="0" step="0.001" bind:value={getQuickBag,setQuickBag} onfocus={() => (scaleTarget = { kind: 'doc-bag', index: 0 })}/></label>
        <label class="field"><span class="label">Net (g)</span><Input type="number" min="0.001" step="0.001" bind:value={getNetDisplay,setNetDisplay}/></label>
       {/if}
       <RateInput label={byPiece?'Rate (₹ / piece)':'Rate (₹)'} unit={byPiece?null:'g'} min="0" list="line-rates" data-line-rate bind:value={lineRate}/>
       <label class="field"><span class="label">GST (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={lineGst}/></label>
       {@render worked('Amount',draft?money(draft.amountPaise):'—')}
      </div>
      {@render touchChips()}
      <div class="grid grid-cols-2 gap-3 @2xl:grid-cols-4">
       {#if imit&&!byPiece}<label class="field"><span class="label">Pieces</span><Input type="number" min="0" step="1" bind:value={linePieces}/></label>
       {:else if !imit}<label class="field"><span class="label">{stockIn?'Stored in stock at (%)':'Taken from stock at (%)'}</span><Input type="number" min="0.01" max="100" step="0.01" list="line-touches" bind:value={lineTouch}/></label>{/if}
       {@render rackField(true)}
      </div>
     {:else if entry==='retail'}
      <div class="grid grid-cols-2 gap-3 @lg:grid-cols-3 @3xl:grid-cols-4">
       {@render productField()}
       <label class="field"><span class="label flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5"><span>{bagTotalDisplay>0&&!imit?'Gross (g)':'Qty (g)'}</span>{#if scaleWeight!==null}<button type="button" class="ml-1 inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.2 text-[11px] font-medium text-amber-700 hover:bg-amber-500/20" onclick={applyScaleWeight} title="Scale: {scaleWeight} g. Click or press F9 to insert"><Scale class="size-3"/>Scale: {scaleWeight}g (F9)</button>{/if}</span><Input type="number" min="0.001" step="0.001" bind:value={lineWeight} bind:ref={weightEl} onfocus={() => (scaleTarget = { kind: 'doc' })}/></label>
       {#if !imit&&(bagsOpen||bagTotalDisplay>0)}
        <label class="field"><span class="label">Bag (g)</span><Input type="number" min="0" step="0.001" bind:value={getQuickBag,setQuickBag} onfocus={() => (scaleTarget = { kind: 'doc-bag', index: 0 })}/></label>
        <label class="field"><span class="label">Net (g)</span><Input type="number" min="0.001" step="0.001" bind:value={getNetDisplay,setNetDisplay}/></label>
       {/if}
       <label class="field"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" list="line-touches" bind:value={lineTouch} oninput={typedTouch}/></label>
       <label class="field"><span class="label">Wstg (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={lineWastage}/></label>
       {@render worked(rateUnits.g==='kg'?'Rate fine (₹ / kg)':'Rate fine (₹ / g)',draft?money(gramRatePaise(rateUnits.g,retailRate(draft),retailRateMilli(draft))):'—')}
       {#if product?.retail?.variants?.length}<label class="field"><span class="label">Variant</span><NativeSelect class="w-full" value={lineVariant} onchange={e=>pickVariant(e.currentTarget.value)}><option value="">Its own price</option>{#each product.retail.variants as v (v.id)}<option value={v.id}>{v.name}</option>{/each}</NativeSelect></label>{/if}
       <label class={['field',!extras.rate&&'hidden']}><span class="label">Rate by</span><NativeSelect class="w-full" bind:value={lineRetailUnit}>{#each retailUnits as [value,label] (value)}<option {value}>{value===''?'Labour ₹ a gram':value==='pc'?'Labour ₹ a piece':label}</option>{/each}</NativeSelect></label>
       {#if lineRetailUnit}<label class="field"><span class="label">Pieces</span><Input type="number" min="1" step="1" bind:value={linePieces}/></label>{/if}
       <RateInput label={lineRetailUnit==='fixed'?'Price (₹ a piece)':lineRetailUnit==='pc'?'Labour (₹ a piece)':'Labour (₹)'} unit={lineRetailUnit?null:'g'} min="0" list="line-rates" data-line-rate bind:value={lineRate}/>
       <RateInput label="Fine rate (₹)" min="0" title="The current fine rate; it stays for the next line. Typed a price at purity + wstg? Press Alt+C to turn it into the fine rate." bind:value={lineFineRate}>{#snippet extra()}<button type="button" class="ml-1 shrink-0 rounded bg-muted px-1.5 text-[11px] font-medium hover:bg-black hover:text-white" onclick={fineFromPrice} title="The price typed is for purity + wstg: turn it into the 100% fine rate (Alt+C)">To fine (Alt C)</button>{/snippet}</RateInput>
       {@render worked('Amount',draft?money(draft.amountPaise):'—')}
      </div>
      {@render touchChips()}
      <div class="grid grid-cols-2 gap-3 @2xl:grid-cols-4">{@render stockPurity()}</div>
     {:else}
      <div class="grid grid-cols-2 gap-3 @lg:grid-cols-3">
       {@render productField()}
       <!-- A metal without touch (General) bills by weight or by pieces: the rate type picks which one is entered (always pieces when
            Settings counts it by piece, byPiece). -->
       {#if imit&&!byPiece}<label class={['field',!extras.rate&&'hidden']}><span class="label">Rate by</span><NativeSelect class="w-full" bind:value={lineRateType} onchange={fillRate}><option value="weight">Weight (₹ per {wUnit})</option><option value="piece">Piece (₹ per piece)</option></NativeSelect></label>{/if}
       {#if !byPiece&&(!imit||lineRateType==='weight')}<label class="field"><span class="label flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5"><span>{!imit&&bagTotalDisplay>0?`Gross (${wUnit})`:`Weight (${wUnit})`}</span>{#if scaleWeight!==null}<button type="button" class="ml-1 inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.2 text-[11px] font-medium text-amber-700 hover:bg-amber-500/20" onclick={applyScaleWeight} title="Scale: {scaleWeight} g. Click or press F9 to insert"><Scale class="size-3"/>Scale: {scaleWeight}g (F9)</button>{/if}</span><Input type="number" min={imit?0:unitStep(wUnit)} step={unitStep(wUnit)} bind:value={lineWeight} bind:ref={weightEl} onfocus={() => (scaleTarget = { kind: 'doc' })}/></label>{/if}
       {#if !imit&&!byPiece&&bagRows.length<=1}<label class="field"><span class="label">Bag ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="0" bind:value={getQuickBag,setQuickBag} onfocus={() => (scaleTarget = { kind: 'doc-bag', index: 0 })}/></label>{/if}
       {#if !imit&&!byPiece}<label class="field"><span class="label">Net ({wUnit})</span><Input type="number" min={unitStep(wUnit)} step={unitStep(wUnit)} bind:value={getNetDisplay,setNetDisplay}/></label>{/if}
       {#if imit}{#if byPiece||lineRateType==='piece'}<label class="field"><span class="label">Pieces</span><Input type="number" min="1" step="1" bind:value={linePieces} bind:ref={weightEl} onfocus={() => (scaleTarget = { kind: 'doc' })}/></label>{/if}
       {:else}<label class="field"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" list="line-touches" bind:value={lineTouch} oninput={typedTouch}/></label>
       <label class="field"><span class="label">Wastage (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={lineWastage}/></label>{/if}
      </div>
      {@render touchChips()}
      <div class="grid grid-cols-2 gap-3 @lg:grid-cols-[repeat(auto-fit,minmax(9rem,1fr))]">
       {#if !imit}{@render stockPurity()}<label class={['field',!extras.rate&&'hidden']}><span class="label">Rate by</span><NativeSelect class="w-full" bind:value={lineRateType} onchange={fillRate}><option value="weight">Weight (₹ per {wUnit})</option><option value="piece">Piece (₹ per piece)</option></NativeSelect></label>{/if}
       {#if lineRateType==='piece'&&!imit}<label class="field"><span class="label">Pieces</span><Input type="number" min="1" step="1" bind:value={linePieces}/></label>{/if}
       <RateInput label={lineRateType==='piece'?'Rate (₹ per piece)':'Rate (₹)'} unit={lineRateType==='piece'?null:wUnit} places={wUnit==='g'?4:2} min="0" list="line-rates" data-line-rate bind:value={lineRate}/>
       {@render rackField(true)}
      </div>
      {#if !imit}<details class="rounded-md border" data-bags bind:open={bagsOpen}>
       <summary class="flex cursor-pointer items-center justify-between gap-2 px-3 py-2 font-medium">Bags<span class="label font-normal tabular-nums">{draft?.bagCount?bagsLabel(draft):'Deducted from the weight'}</span></summary>
       <div class="grid gap-2 border-t p-3">
        {#each bagRows as b,i (b.key)}<div class="grid grid-cols-[1fr_1fr_auto] items-center gap-2 @md:grid-cols-[1fr_1fr_6rem_auto]">
         <Input data-bag-count aria-label={`Bag row ${i+1}: bags`} type="number" min="1" step="1" placeholder="Bags" bind:value={b.count}/>
         <Input aria-label={`Bag row ${i+1}: weight of one bag (${wUnit})`} type="number" min="0" step={unitStep(wUnit)} placeholder={`Bag weight ${wUnit}`} bind:value={b.bag} onfocus={() => (scaleTarget = { kind: 'doc-bag', index: i })} onkeydown={e=>bagEnter(e,i)}/>
         <span class="label text-right tabular-nums @max-md:hidden">{b.count&&b.bag?`= ${bagWeight(Math.round(b.count)*fromUnit(b.bag,wUnit),wUnit)}`:''}</span>
         <Button type="button" variant="ghost" size="icon" aria-label={`Remove bag row ${i+1}`} disabled={bagRows.length===1} onclick={()=>bagRows.splice(i,1)}><Trash2/></Button></div>{/each}
        <Button type="button" variant="outline" size="sm" class="justify-self-start" onclick={()=>bagRows.push(bagRow())}><Plus data-icon="inline-start"/>Add bag row</Button>
       </div>
      </details>{/if}
     {/if}
     {#if (kind==='invoices'||kind==='retail')&&!stockIn&&product&&!lineTag&&hasSavedBarcodes}
      {const showBarcodeControls=$derived(removeBarcodesOpen||!!lineRemoveRangeId||lineTags.length>0||rangeListOpen)}
      <div class="grid gap-2 rounded-md border border-sky-200 bg-sky-50/40 p-3 text-sm">
       <div class="flex flex-wrap items-center justify-between gap-2">
        <label class="flex cursor-pointer items-center gap-2 font-medium">
         <Checkbox checked={showBarcodeControls} onCheckedChange={v=>{const on=!!v;removeBarcodesOpen=on;if(!on){lineRemoveRangeId='';lineRemoveCount=0;rangeListOpen=false;selectedRangeLabelIds=[]}}}/>
         <span>Select weight range to remove barcodes · {prodLabelSum?.total.pieces ?? 0} pc{(prodLabelSum?.total.pieces ?? 0) === 1 ? '' : 's'} available</span>
        </label>
        {#if showBarcodeControls}
         <div class="flex flex-wrap items-center gap-1.5">
          {#if suggestedRange && (prodLabelSum?.ranges?.[suggestedRange.id]?.pieces ?? 0) > 0}
           <Button type="button" size="sm" variant="outline" class="h-7 text-xs" onclick={()=>{lineRemoveRangeId=suggestedRange!.id;if(!lineRemoveCount)lineRemoveCount=1}}>Match: {weightRangeText(suggestedRange,rangeTypeOf(product))}</Button>
          {/if}
          <Button type="button" size="sm" variant="outline" class="h-7 text-xs" onclick={()=>{rangeListOpen=!rangeListOpen;if(rangeListOpen)void loadRangeLabels(lineRemoveRangeId)}}>{rangeListOpen?'Hide barcodes':'Pick / remove barcodes'}</Button>
         </div>
        {/if}
       </div>
       {#if showBarcodeControls}
        {#if lineTags.length}
         <div class="flex flex-wrap items-center gap-1.5 text-xs">
          <span class="label">Selected barcodes:</span>
          {#each lineTags as t (t)}<Button type="button" size="sm" variant="secondary" class="h-6 px-2 text-xs" onclick={()=>lineTags=lineTags.filter(x=>x!==t)}>{t} ×</Button>{/each}
         </div>
        {:else}
         <div class="grid gap-2 sm:grid-cols-[1fr_7rem_auto] sm:items-end">
          <label class="field">
           <span class="label">Remove barcode from range (manual)</span>
           <NativeSelect class="w-full" bind:value={lineRemoveRangeId} onchange={()=>{if(lineRemoveRangeId&&!lineRemoveCount)lineRemoveCount=1;if(!lineRemoveRangeId)lineRemoveCount=0;if(rangeListOpen)void loadRangeLabels(lineRemoveRangeId)}}>
            <option value="">Do not remove barcodes</option>
            {#each rangeStockOptions as ro (ro.id)}<option value={ro.id}>{ro.label} ({ro.pieces} pc{ro.pieces===1?'':'s'} · {grams(ro.netMg)})</option>{/each}
            <option value="_all">Any range ({prodLabelSum?.total.pieces ?? 0} pcs)</option>
           </NativeSelect>
          </label>
          <label class="field">
           <span class="label">Pieces</span>
           <Input type="number" min="0" max={lineRemoveRangeId==='_all'?(prodLabelSum?.total.pieces??0):(rangeStockOptions.find(x=>x.id===lineRemoveRangeId)?.pieces??(prodLabelSum?.total.pieces??0))} step="1" bind:value={lineRemoveCount} disabled={!lineRemoveRangeId}/>
          </label>
          <Button type="button" size="sm" variant="outline" disabled={!lineRemoveRangeId||lineRemoveCount<1} onclick={()=>void removeLabelsNow()} title="Remove from barcode range immediately">Remove now</Button>
         </div>
         {#if lineRemoveRangeId&&lineRemoveCount>0}<span class="label text-xs">Saving this invoice will also remove {lineRemoveCount} barcode{lineRemoveCount===1?'':'s'} from the selected range.</span>{/if}
        {/if}
        {#if rangeListOpen}
         <div class="grid gap-1.5 max-h-52 overflow-y-auto rounded border bg-white p-2">
          {#if rangeLabelsBusy}<span class="label text-xs">Loading barcodes…</span>
          {:else if rangeLabels.length}
           {#if selectedRangeLabelIds.length}
            <div class="flex flex-wrap items-center justify-between gap-2 border-b pb-1.5 text-xs">
             <span class="font-medium">{selectedRangeLabelIds.length} selected</span>
             <div class="flex items-center gap-1.5">
              <Button type="button" size="sm" variant="destructive" class="h-6 px-2 text-xs" onclick={()=>void removeLabelsNow([...selectedRangeLabelIds])}>Delete {selectedRangeLabelIds.length}</Button>
              <Button type="button" size="sm" variant="ghost" class="h-6 px-2 text-xs" onclick={()=>selectedRangeLabelIds=[]}>Clear</Button>
             </div>
            </div>
           {/if}
           {#each rangeLabels as lbl (lbl.id)}
            <div class="flex flex-wrap items-center justify-between gap-2 border-b py-1 text-xs last:border-b-0 tabular-nums">
             <label class="flex cursor-pointer items-center gap-2">
              <Checkbox checked={selectedRangeLabelIds.includes(lbl.id)} onCheckedChange={v=>{selectedRangeLabelIds=v?[...selectedRangeLabelIds,lbl.id]:selectedRangeLabelIds.filter(x=>x!==lbl.id)}}/>
              <span><code>{lbl.tag}</code> · Net {grams(lbl.netMg)}{lbl.grossMg?` (G ${grams(lbl.grossMg)}${lbl.bagMg?` − Bag ${bagWeight(lbl.bagMg)}`:''})`:''}{lbl.touchBps?` · ${percent(lbl.touchBps)}`:''}{lbl.size?` · ${lbl.size}`:''}</span>
             </label>
             <span class="flex items-center gap-1">
              <Button type="button" size="sm" variant="outline" class="h-6 px-2 text-xs" onclick={()=>useSavedLabelOnLine(lbl)}>Use on line</Button>
              <Button type="button" size="sm" variant="ghost" class="h-6 px-2 text-xs text-destructive" onclick={()=>void removeLabelsNow([lbl.id])}>Remove</Button>
             </span>
            </div>
           {/each}
          {:else}<span class="label text-xs">No saved barcodes in this range.</span>{/if}
         </div>
        {/if}
       {/if}
      </div>
     {/if}
     {#if kind==='orders'}<div class={['grid gap-2',imit?'@lg:grid-cols-2':'@xl:grid-cols-[1fr_10rem_1fr]']}><label class="field"><span class="label">Name for the party (optional)</span><Input maxlength={120} placeholder={product?.name||lineDescription||'Its own name'} bind:value={lineLabel}/></label>{#if !imit}<label class="field"><span class="label">Purity up to (%)</span><Input type="number" min="0.01" max="100" step="0.01" placeholder="Blank: one purity" title="Asks for purity from the line's purity up to this" bind:value={lineTouchTo}/></label>{/if}<label class="field"><span class="label">Comment for the party (optional)</span><Input maxlength={300} placeholder="e.g. plain finish, 18 inch" bind:value={lineNote}/></label></div>{/if}
     {#if stockNote}<p class="text-destructive" role="alert">{stockNote}</p>{/if}
     <div class="flex flex-wrap items-center justify-between gap-2 rounded-md bg-muted px-3 py-2"><span class="label tabular-nums">{#if !draft}{entry==='tax'?'Amount = qty × rate':entry==='retail'?'Rate fine = fine rate × (purity + wstg) · Amount = qty × rate fine + qty × labour':imit?'Net = weight − total bag weight · stock moves by net weight and pieces':'Net = weight − total bag weight · Fine = net × (purity + wastage)'}{:else if entry==='tax'}{unitWeight(draft.netWeightMg,'g')} × {moneyRate(draft.ratePaise,draft.rateMilli)} / g = {money(draft.amountPaise)}{draft.taxBps?` · GST ${percent(draft.taxBps)}`:''}{:else if entry==='retail'}{draft.retailUnit==='fixed'?`${draft.pieces} × ${moneyRate(draft.ratePaise,draft.rateMilli)} a piece`:`${unitWeight(draft.netWeightMg,'g')} × ${money(retailRate(draft))} / g + ${draft.retailUnit==='pc'?`${draft.pieces} × ${moneyRate(draft.ratePaise,draft.rateMilli)} a piece`:`labour ${money(retailLabour(draft))}`}`} = {money(draft.amountPaise)}{:else}Weight {unitWeight(draft.weightMg,wUnit)}{draft.bagCount?` − ${draft.bagCount} bag${draft.bagCount>1?'s':''} · ${unitWeight(draft.bagWeightMg,wUnit)}`:''} · Net {unitWeight(draft.netWeightMg,wUnit)}{imit?` · ${draft.pieces} pcs`:` · Fine ${unitWeight(draft.fineMg,wUnit)}`} · Amount {money(draft.amountPaise)}{/if}{#if draft?.stockTouchBps} · billed at {percent(draft.touchBps)}, stock at {percent(draft.stockTouchBps)}{/if}</span><div class="flex gap-2">{#if editIndex>=0}<Button type="button" size="sm" variant="ghost" onclick={clearLine}>Cancel</Button><Button type="button" size="sm" onclick={addLine} title="Enter or Alt+L"><Pencil data-icon="inline-start"/>Update line {editIndex+1}</Button>{:else}<Button type="button" size="sm" onclick={addLine} title="Enter or Alt+L"><Plus data-icon="inline-start"/>Add line</Button>{/if}</div></div>
    </section>
    <section class="form-card"><div class="flex flex-wrap items-center justify-between gap-2">{@render head(Layers,`Lines (${lines.length})`)}
     <div class="flex flex-wrap gap-2">{#if rackable&&!rackAll}<Button type="button" size="sm" variant="outline" title="Makes a rack and puts every product of this purchase on it" onclick={rackFromBill}><Warehouse data-icon="inline-start"/>Create a rack</Button>{/if}
     {#if canTouch&&lines.length&&!picked.length}<Button type="button" size="sm" variant="outline" title="Give samples of these products to a purity place" onclick={()=>touchOpen=true}><FlaskConical data-icon="inline-start"/>Give for purity</Button>{/if}
     {#if lines.length && !byPiece && hasFeature('printing')}<Button type="button" size="sm" variant="outline" onclick={openWeightCheck}><Scale data-icon="inline-start"/>Check total weight</Button>{/if}</div></div>
     <!-- What the ticked lines can be given, in three rows: who is ticked and what is done with them, the figures they all take, and a rack. -->
     {#if picked.length}<div class="overflow-hidden rounded-lg border" role="group" aria-label="Change the selected lines">
      <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 border-b bg-muted/60 py-2 pr-2 pl-3">
       <div class="flex items-center gap-1"><span class="font-medium tabular-nums">{picked.length} selected</span><Button type="button" size="sm" variant="ghost" onclick={()=>picked=[]}><X data-icon="inline-start"/>Clear</Button></div>
       <div class="flex flex-wrap gap-2">{#if canTouch}<Button type="button" size="sm" variant="outline" onclick={()=>touchOpen=true}><FlaskConical data-icon="inline-start"/>Give for purity</Button>{/if}
        <Button type="button" size="sm" variant="destructive" onclick={deleteBulk}><Trash2 data-icon="inline-start"/>Delete {picked.length}</Button></div>
      </div>
      <div class="flex flex-wrap items-end gap-3 p-3">
       {#if entry!=='tax'&&!imit}<label class="field min-w-0 flex-1 basis-32"><span class="label">Wastage (%)</span><Input type="number" min="0" max="100" step="0.01" placeholder="Same" bind:value={bulkWst}/></label>{/if}
       {#if !imit}<label class="field min-w-0 flex-1 basis-32"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" placeholder="Same" bind:value={bulkTouch}/></label>{/if}
       <RateInput fieldClass="min-w-0 flex-1 basis-40" label={entry==='retail'?'Labour (₹)':entry!=='tax'&&lineRateType==='piece'?'Rate (₹ / piece)':'Rate (₹)'} unit={entry==='retail'||entry==='tax'?'g':lineRateType==='piece'?null:wUnit} places={entry!=='retail'&&entry!=='tax'&&wUnit==='kg'?2:3} min="0" placeholder="Same" bind:value={bulkRate}/>
       <Button type="button" onclick={applyBulk}><Check data-icon="inline-start"/>Apply</Button>
      </div>
      {#if (kind==='invoices'||kind==='estimates')&&stockIn}<div class="border-t p-3">{#key rackAll}<GoToRack {racks} onmove={goToRack} create={canRack?createRack:undefined} startNew={rackAll}/>{/key}</div>{/if}
     </div>{/if}
     {#if lines.length}<div class="-mx-2 overflow-x-auto"><LineTable {lines} style={entry} unit={wUnit} marked={editIndex} warn touched={!imit} saved={savedLine} bind:selected={picked} taxOf={(_,i)=>taxed[i]?.taxPaise??0}>{#snippet actions(i)}<Button type="button" variant="ghost" size="icon-sm" aria-label={`Edit ${lines[i].description}`} title="Edit this line" onclick={()=>editLine(i)}><Pencil/></Button><Button type="button" variant="ghost" size="icon-sm" aria-label={`Remove ${lines[i].description}`} title="Remove this line" onclick={()=>removeLine(i)}><Trash2/></Button>{/snippet}</LineTable></div>{:else}<p class="label rounded-md border border-dashed px-3 py-6 text-center">No lines yet. Add a product above.</p>{/if}
     {#if issuing&&shortages.length}<StockShortages {shortages} unit={wUnit} imitation={imit} code={start.code} {store} onedit={editLine} current={async()=>{await lists?.current()}}/>{/if}
     {@render heldNote(heldShort,heldLines,'bill')}
    </section>
    {#if kind==='orders'}<div class="form-card"><OrderFiles order={editing?(records.find(x=>x.id===start.id)??start):undefined} {store} writable bind:waiting={orderFiles}/></div>{/if}
    <section class={['form-card',!extras.notes&&'hidden']}>{@render head(StickyNote,'Notes')}<Textarea name="notes" aria-label="Notes" maxlength={2000} rows={2} value={start.notes}/></section>
   </div>
   <aside class="form-card beside-form">{@render head(Wallet,'Summary')}
    <dl class="grid gap-1.5">
     {#if !byPiece}<div class="sum-row"><dt>{entry==='full'?'Net weight':'Total qty'}</dt><dd>{unitWeight(netTotal,entry==='full'?wUnit:'g')}</dd></div>{/if}
     {#if entry==='full'&&!imit}<div class="sum-row"><dt>Fine {recordMetal.toLowerCase()}</dt><dd>{unitWeight(lineFine,wUnit)}</dd></div>{/if}
     {#if touchOut}<div class="sum-row"><dt>Out for purity</dt><dd>{touchOut} · {grams(lines.reduce((s,l)=>s+samplesMg(l),0))}</dd></div>{/if}
     {#if imit}<div class="sum-row"><dt>Pieces</dt><dd>{lines.reduce((s,l)=>s+l.pieces,0)}</dd></div>{/if}
     <div class="sum-row"><dt>Subtotal</dt><dd>{money(subtotal)}</dd></div>
     {#if isRetail}<label class="sum-row items-center"><span>Discount (₹)</span><Input class="h-8 w-28 text-right" type="number" min="0" step="0.01" placeholder="0.00" bind:value={discount}/></label>{/if}
     {#if (kind==='invoices'||kind==='retail'||kind==='estimates')&&noTax}<div class="sum-row"><dt>Tax</dt><dd>Without tax</dd></div>{:else}{#each gstRows(taxed,igst) as x}<div class="sum-row"><dt>{x.label}</dt><dd>{money(x.paise)}</dd></div>{/each}{/if}
     <div class="sum-row border-t pt-2 text-base font-semibold"><dt>Total</dt><dd>{money(total)}</dd></div>
    </dl>
    {#if earnsOnBill&&partners.length}<div class="grid gap-2 border-t pt-3">
     <label class="field"><span class="label">Affiliate partner who sold it (optional)</span><NativeSelect class="w-full" aria-label="Affiliate partner" bind:value={affiliateId} onchange={e=>pickPartner(e.currentTarget.value)}><option value="">None</option>{#each partners as p (p.id)}<option value={p.id}>{p.name}{p.affInvoiceBps?` · ${percent(p.affInvoiceBps)}`:''}</option>{/each}</NativeSelect></label>
     {#if partner}<label class="sum-row items-center"><span>Commission (%)</span><Input class="h-8 w-24 text-right" type="number" min="0.01" max="100" step="0.01" inputmode="decimal" placeholder="0.00" bind:value={affiliatePct}/></label>
      <div class="sum-row"><dt>{invType==='sales_return'?`Commission taken back from ${partner.name}`:`Commission to ${partner.name}`}</dt><dd>{money(billCommission)}</dd></div>
      <p class="label">Of the bill before tax. It goes on {partner.name}'s balance as their own entry, and follows this bill when it changes.</p>{/if}
    </div>{/if}
    {#if (kind==='invoices'||kind==='estimates')&&customer&&extras.balance}<BalanceChange fine={!imit} entry={kind==='estimates'?'On convert (estimate)':own?'This bill (edited)':'This bill'} metal={recordMetal} beforePaise={basePaise} afterPaise={projected} beforeFineMg={baseFine} afterFineMg={baseFine+docSign*lineFine} at={start.balance?.at}/>
     {#if kind==='invoices'&&!imit}<FineActivity kind="customers" id={customer.id} metal={recordMetal} partyName={customer.name} fallbackFineMg={fineOf(customer,recordMetal)} docFineAt={start.balance?.at??''} refreshKey={`${customer.rev??''}:${start.rev??''}`} lazy bind:modalOpen={fineModalOpen} shortcut="Alt+F" onLiveFine={mg=>{if(customer&&mg!==fineOf(customer,recordMetal))void store?.refresh()}}/>{/if}
    {:else if (kind==='invoices'||kind==='estimates')&&!isRetail&&!customer}<p class="label">Choose the {isVendor?'supplier':'customer'} to see their balance{imit?'':' and fine'}{kind==='estimates'?' when converted':''}.</p>{/if}
    {@render roomLeft()}
    <p class="label">{entry==='full'?`Amount = net (${wUnit}) × rate per ${wUnit}, or pieces × rate. `:''}{isRetail?'Saving issues the bill and removes stock, then asks how it was paid: cash or UPI. ':''}{isRetail?'':kind==='invoices'&&own?'This invoice is issued: saving reverses its stock and balance and posts the corrected one.':kind==='invoices'?`Saving issues it at once: it ${docSign>0?`removes stock and adds the ${entry==='tax'||imit?'':'fine and '}amount to`:`adds stock and takes the ${entry==='tax'||imit?'':'fine and '}amount off`} the ${isVendor?'supplier':'customer'}'s balance.`:kind==='orders'?'An order changes no stock or balance. When it is ready, invoice it to make a draft sales invoice from these lines.':`An estimate changes no stock or customer balance until it is converted to an invoice (converting it ${docSign>0?'takes stock out and adds to':'brings stock in and takes off'} their balance, and removes the estimate).`}{entry==='tax'?' A With Tax bill is in rupees, so no fine moves.':''}</p>
   </aside>
  </div>
 {:else if kind==='payments'}
  <div class="grid gap-4 xl:grid-cols-[minmax(0,1fr)_20rem] xl:items-start">
   <div class="@container grid min-w-0 gap-4">
    <section class="form-card">{@render head(Wallet,direction==='received'?'Received from customer':payParty==='customer'?'Paid to customer':'Paid to vendor')}
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={payFlow} onValueChange={v=>{if(!v)return;direction=v==='received'?'received':'paid';payParty=v==='paid-vendor'?'vendor':'customer';invoiceId='';linkChosen=false}} aria-label="Payment direction">{#each [['received','Received from customer'],['paid-vendor','Paid to vendor'],['paid-customer','Paid to customer']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
     <div class="grid gap-3 @md:grid-cols-[minmax(0,1fr)_11rem]">
      <div class="field"><span class="label">{isVendor?'Vendor':'Customer'}: search by name, business, phone or code</span><Combobox label={isVendor?'Vendor':'Customer'} placeholder="Start typing a name or phone" options={customerOptions} search={customerSearch} loading={lists?.waiting('customers')} partial={!!lists&&!lists.whole('customers')} bind:value={customerId} onchange={()=>{invoiceId='';linkChosen=false}}/></div>
      <label class="field"><span class="label">Date</span><Input name="date" type="date" value={start.date} required/></label>
     </div>
     {#if customer}{@render partyFacts(customer)}{/if}
    </section>
    <section class="form-card">{@render head(Coins,imit?'Cash':'Cash, fine and fine cut',imit?`${recordMetal} has no fine, so payments take cash rows, by as many methods as you need.`:'Add as many rows as you need: cash by several methods, fine, and fine cuts at their own rates.')}
     <div class="grid gap-2">
      {#each payRows as row,i (row)}{const p=$derived(parts[i])}
       <div class={['grid grid-cols-2 items-end gap-2 rounded-md border p-3',minus(p)&&'border-amber-300 bg-amber-50/40',row.mode==='cash'?'@xl:grid-cols-[8.5rem_1fr_1fr_4.5rem]':'@xl:grid-cols-[8.5rem_1fr_1fr_1fr_4.5rem]']} data-pay-row={i}>
        <label class="field col-span-2 @xl:col-span-1"><span class="label">Row {i+1}</span><NativeSelect class="w-full" aria-label={`Row ${i+1}: cash, fine or fine cut`} bind:value={row.mode}>{#each Object.entries(payModes).filter(([v])=>!imit||v==='cash') as [value,label] (value)}<option {value}>{label}</option>{/each}</NativeSelect></label>
        {#if row.mode==='cash'}
         <label class="field"><span class="label">Amount (₹)</span><Input type="number" step="0.01" placeholder="0.00" bind:value={row.amount}/></label>
         <label class="field"><span class="label">Method</span><NativeSelect class="w-full" bind:value={row.method}>{#each payMethods as m (m)}<option>{m}</option>{/each}</NativeSelect></label>
        {:else}
         <label class="field"><span class="label">Weight ({wUnit})</span><Input type="number" step={unitStep(wUnit)} placeholder="0.000" aria-label={`Row ${i+1}: weight of the ${recordMetal.toLowerCase()}`} bind:value={row.weight} onfocus={() => (scaleTarget = { kind: 'pay', index: i })}/></label>
         <label class="field"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" inputmode="decimal" placeholder="100" aria-label={`Row ${i+1}: purity in percent, 100 when blank`} bind:value={row.touch}/></label>
         {#if row.mode==='fine'}<label class="field"><span class="label">Fine {recordMetal.toLowerCase()} ({wUnit})</span><Input type="text" readonly tabindex={-1} class="bg-muted font-semibold tabular-nums" aria-label={`Row ${i+1}: fine, worked out`} value={weightIn(p.fineMg,wUnit)}/></label>
         {:else}<RateInput label="Rate (₹)" unit={wUnit} places={wUnit==='kg'?2:3} min="0" placeholder="0.00" bind:value={row.rate}/>{/if}
        {/if}
        <div class="col-start-2 flex justify-self-end @xl:col-start-auto"><Button type="button" variant="ghost" size="icon" aria-label={`Row ${i+1}: make it ${minus(p)?'plus':'minus'}`} title="Plus or minus" disabled={!(row.mode==='cash'?row.amount:row.weight)} onclick={()=>flip(row)}><Diff/></Button><Button type="button" variant="ghost" size="icon" aria-label={`Remove row ${i+1}`} disabled={payRows.length===1} onclick={()=>payRows.splice(i,1)}><Trash2/></Button></div>
        {#if row.mode!=='cash'}<p class="label col-span-full tabular-nums">{#if p.fineMg}Fine = {grams(p.weightMg??p.fineMg)} × {percent(p.touchBps??10000)} = {grams(p.fineMg)}{row.mode==='cut'?` × ${unitRate(cutKgPaise(p),rateUnits[wUnit])} = ${money(p.amountPaise)}.`:'.'} {:else}Enter the weight; purity left blank is 100%.{/if}{#if row.mode==='fine'}{' '}{(direction==='paid')!==(p.fineMg<0)?'Given to them; it leaves':'Taken from them; it enters'} metal stock.{/if}</p>{/if}
        {#if minus(p)}<p class="col-span-full flex items-start gap-1.5 text-sm text-amber-800" role="alert"><TriangleAlert class="mt-0.5 size-4 shrink-0"/>{back(p)}</p>{/if}
       </div>
      {/each}
     </div>
     <div class="flex flex-wrap gap-2">
      <Button type="button" variant="outline" size="sm" onclick={()=>addRow('cash')} title="Alt+1"><Banknote data-icon="inline-start"/>Cash</Button>
      {#if !imit}<Button type="button" variant="outline" size="sm" onclick={()=>addRow('fine')} title="Alt+2"><Coins data-icon="inline-start"/>Fine</Button>
      <Button type="button" variant="outline" size="sm" onclick={()=>addRow('cut')} title="Alt+3"><Scissors data-icon="inline-start"/>Fine cut</Button>{/if}
     </div>
     {#if payable.length&&cashPaise>0}<label class="field"><span class="label">Cash against {direction==='paid'?'purchase':'sales'} invoice (optional)</span><NativeSelect class="w-full" bind:value={invoiceId} onchange={()=>linkChosen=true}><option value="">Not linked</option>{#each payable as inv}<option value={inv.id}>{inv.code} · due {money(due(inv))}</option>{/each}</NativeSelect></label>{/if}
    </section>
    <section class={['form-card',!extras.notes&&'hidden']}>{@render head(StickyNote,'Notes')}<Textarea name="notes" aria-label="Notes" maxlength={2000} rows={2} value={start.notes}/></section>
   </div>
   <aside class="form-card beside-form">{@render head(ReceiptText,'Summary')}
    <dl class="grid gap-1.5">
     <div class="sum-row"><dt>Cash{cashMethods&&cashMethods!=='Cash'?` · ${cashMethods}`:''}</dt><dd>{cashPaise?money(cashPaise):'—'}</dd></div>
     {#if !imit}<div class="sum-row"><dt>Fine {recordMetal.toLowerCase()}</dt><dd>{fineMg?grams(fineMg):'—'}</dd></div>
     <div class="sum-row"><dt>Fine cut{cutMg?` · ${grams(cutMg)}`:''}</dt><dd>{cutMg?money(cutPaise):'—'}</dd></div>{/if}
    </dl>
    {#if anyMinus}<p class="flex items-start gap-1.5 rounded-md border border-amber-300 bg-amber-50 px-3 py-2 text-sm text-amber-800" role="alert"><TriangleAlert class="mt-0.5 size-4 shrink-0"/>This payment has minus rows: they go the other way. Check them before saving.</p>{/if}
    {#if customer&&extras.balance}<BalanceChange fine={!imit} entry={own?'This payment (edited)':'This payment'} metal={recordMetal} beforePaise={basePaise} afterPaise={afterPaise} beforeFineMg={baseFine} afterFineMg={afterFine} at={start.balance?.at}/>
     {#if !imit}<FineActivity kind="customers" id={customer.id} metal={recordMetal} partyName={customer.name} fallbackFineMg={fineOf(customer,recordMetal)} docFineAt={start.balance?.at??''} refreshKey={`${customer.rev??''}:${start.rev??''}`} lazy bind:modalOpen={fineModalOpen} shortcut="Alt+F" onLiveFine={mg=>{if(customer&&mg!==fineOf(customer,recordMetal))void store?.refresh()}}/>{/if}
    {:else if !customer}<p class="label">Choose the {isVendor?'vendor':'customer'} to see their balance before and after.</p>{/if}
    {@render roomLeft()}
    <p class="label">{direction==='paid'?'Cash and fine paid lower what you owe them.':'Cash and fine received lower what they owe.'} A fine cut takes its fine off the fine balance and puts its amount (fine × rate) on the ₹ balance.</p>
   </aside>
  </div>
 {:else if kind==='employees'}
  {const empHasDiff=$derived(!imit&&(empType!=='affiliate'&&(employeeTpl.length?employeeTpl.some(id=>company.workTemplates?.find(t=>t.id===id)?.type==='diff'):(company.workTemplates??[]).some(t=>t.type==='diff'))||!!fineOf(start,recordMetal)||!!fineOf(start,recordMetal,true)))}
  <div class="grid gap-4 md:grid-cols-2">
   <section class="form-card md:col-span-2">{@render head(HardHat,'Employee details','Each word of a name starts with a capital letter.')}
    <div class="grid-form">
     <label class="field"><span class="label">Employee name</span><Input name="name" required minlength={2} maxlength={160} value={start.name} oninput={title} autocomplete="off" placeholder="Mahesh Soni"/></label>
     <label class="field"><span class="label">Phone numbers (separate with commas)</span><Input name="phones" type="tel" maxlength={300} value={start.phones.join(', ')} placeholder="+91 98765 43210"/></label>
    </div>
    <label class="field"><span class="label">Address</span><Input name="address" maxlength={500} value={start.address}/></label>
   </section>
   <section class="form-card">{@render head(Scale,'Opening balance','Use minus when you owe them.')}
    <div class="grid-form">
     <label class="field"><span class="label">Opening amount (₹)</span><Input name="openingPaise" type="number" step="0.01" value={start.openingPaise/100}/></label>
     {#if empHasDiff}<label class="field"><span class="label">Opening weight {recordMetal.toLowerCase()} ({wUnit})</span><Input name={recordMetal==='Silver'?'openingFineSilverMg':recordMetal==='Gold'?'openingFineGoldMg':'openingFine'} type="number" step={unitStep(wUnit)} value={toUnit(fineOf(start,recordMetal,true),wUnit)} placeholder="0.000"/></label>{/if}
    </div>
   </section>
   <section class="form-card">{@render head(StickyNote,'Notes')}<Textarea name="notes" aria-label="Notes" maxlength={2000} rows={3} value={start.notes}/></section>
   {#if start.employeeType==='self'}<section class="form-card md:col-span-2">{@render head(HardHat,'Company (Self) employee','Built-in default employee representing the company itself. It is available across all metals and cannot be deleted.')}</section>
   {:else}<section class="form-card md:col-span-2">{@render head(Percent,'Employee or affiliate partner','An affiliate partner shows under Employees with an Affiliate tag, and is paid and settled like any employee. They earn commission on the sales bills and works that name them: each commission is their own work entry, which follows its bill or work.')}
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={empType} onValueChange={v=>empType=(v??'') as typeof empType} aria-label="Employee or affiliate partner">{#each [['','Employee'],['affiliate','Affiliate partner']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    {#if empType==='affiliate'}
     <label class="field max-w-xs"><span class="label">Commission on invoices (%), unless a bill sets its own</span><Input type="number" min="0" max="100" step="0.01" inputmode="decimal" placeholder="0.00" bind:value={affInvoice}/></label>
     {#if affWork.length}<div class="field"><span class="label">Commission on works, by template: a percent of the work's amount, or an amount for each work. Blank: none.</span>
      <div class="grid gap-2 sm:grid-cols-2">{#each affWork as w (w.templateId)}<div class="grid grid-cols-[minmax(0,1fr)_7.5rem_6.5rem] items-center gap-2 rounded-md border px-3 py-2"><span class="truncate font-medium">{w.name}</span><NativeSelect size="sm" class="w-full" aria-label={`How commission on ${w.name} works`} bind:value={w.mode}><option value="pct">% of amount</option><option value="amt">₹ a work</option></NativeSelect><Input class="h-8 text-right" type="number" min="0" max={w.mode==='pct'?100:undefined} step="0.01" inputmode="decimal" aria-label={`Commission on ${w.name}`} placeholder="0" bind:value={w.value}/></div>{/each}</div></div>
     {:else}<p class="label">No work templates yet: make them on the Works page to set a commission on works.</p>{/if}
    {/if}
   </section>{/if}
   <section class="form-card md:col-span-2">{@render head(Hammer,'Work templates','The templates this employee works on are the ones offered on their work. Picking the employee on a new work picks one for you (the one of their latest work, else the first ticked) and fills in the rates of their last work on it. None ticked: all of them. Templates are made on the Works page.')}
    {#if company.workTemplates?.length}<ToggleGroup.Root type="multiple" variant="outline" size="sm" value={employeeTpl} onValueChange={v=>employeeTpl=v} aria-label="Work templates">{#each company.workTemplates as t (t.id)}<ToggleGroup.Item value={t.id}>{t.name} · {workTypes[t.type]?.label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    {:else}<p class="label">No work templates yet. Make them on the Works page with Templates.</p>{/if}
   </section>
  </div>
 {:else if kind==='works'}
  <section class="form-card">{@render head(Hammer,'Work','The work goes on the employee’s balance. It moves product stock only when its products have Remove the weight from stock ticked; it never moves metal stock.')}
   {#if start.status==='draft'}<p class="rounded-md border border-blue-500/40 bg-blue-500/10 px-3 py-2 text-sm text-blue-900">Pending: nothing is posted for this work yet. Save & finish counts its amount, product stock and process; Save as pending keeps it waiting.</p>{/if}
   {@render employeeField()}
   {#if customer&&!start.id&&(customer.templateIds?.length??0)>0}<p class="label">Picking {customer.name} picks their template and fills in their last rates; change anything below.</p>{/if}
   <div class="field"><span class="label">Template</span>
    {#if templates.length}<ToggleGroup.Root type="single" variant="outline" size="sm" value={templateId} onValueChange={v=>{const t=templates.find(x=>x.id===v);if(t)pickTemplate(t)}} aria-label="Work template">{#each templates as t (t.id)}<ToggleGroup.Item value={t.id}>{t.name} · {workTypes[t.type]?.label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{/if}
    {#if !templates.length||!templateId}<ToggleGroup.Root type="single" variant="outline" size="sm" value={workType} onValueChange={v=>{if(v){workType=v as WorkType;templateId=''}}} aria-label="Work type">{#each Object.entries(workTypes) as [value,t] (value)}<ToggleGroup.Item {value}>{t.label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
     <span class="label">{templates.length?'Or choose a type without a template.':'No templates yet: choose a type, or make templates on the Works page.'}</span>{/if}
   </div>
   {#if partners.some(p=>p.id!==customerId)}<div class="grid gap-2 sm:grid-cols-[minmax(0,20rem)_1fr] sm:items-end">
    <label class="field"><span class="label">Affiliate partner who brought it (optional)</span><NativeSelect class="w-full" aria-label="Affiliate partner" bind:value={affiliateId}><option value="">None</option>{#each partners.filter(p=>p.id!==customerId) as p (p.id)}<option value={p.id}>{p.name}</option>{/each}</NativeSelect></label>
    {#if partner}<p class={workRule?'label':'text-destructive text-sm'}>{workRule?`${partner.name} earns ${affRuleLabel(workRule)} on this template: ${money(workCommission)}, as their own entry.`:`${partner.name} has no commission on this template; set it on their page.`}</p>{/if}
   </div>{/if}
   <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
    {#each template?.fields??[] as f (f.key)}
     {#if f.worked}{const out=$derived(workOut?.[f.key as 'netMg'|'diffMg'|'fineMg'|'amountPaise'|'weightMg']??0)}{const label=$derived(f.label)}{@render worked(f.unit?`${label} (${f.unit})`:label,f.type==='grams'?grams(out):money(out))}
     {:else if f.type==='date'}<label class="field"><span class="label">{f.label}</span><Input name={f.key} type="date" value={start.date} required/></label>
     {:else if f.type==='text'}<label class="field col-span-2 sm:col-span-3"><span class="label">{f.label}</span><Input name={f.key} required minlength={2} maxlength={160} bind:value={workName} placeholder="e.g. Ring Polish"/></label>
     {:else if f.type==='comment'}<label class="field col-span-full"><span class="label">{f.label}</span><Textarea name="notes" maxlength={2000} rows={2} value={start.notes} placeholder="Anything to remember about this work"/></label>
     {:else if f.type==='pieces'}<div class="field col-span-full"><span class="label">{f.label}</span>
      {#each pieceRows as p,i (i)}<div class="grid grid-cols-2 items-end gap-2 sm:grid-cols-[1fr_6rem_7rem_7rem_auto]"><Input aria-label="Piece name" maxlength={80} list="work-names" bind:value={p.name} onchange={()=>{if(p.rate===undefined)p.rate=pieceRateFor(p.name)}} placeholder="e.g. Ring"/><Input aria-label="Pieces" type="number" min="0" step="1" bind:value={p.pieces} onfocus={() => (scaleTarget = { kind: 'work-piece', index: i })} placeholder="Pieces"/><Input aria-label="Rate per piece (₹)" type="number" min="0" step="0.001" list="piece-rates" bind:value={p.rate} placeholder="₹ each"/><div class="flex h-9 items-center justify-end rounded-md bg-muted px-2.5 tabular-nums">{money(Math.round(Math.round(p.pieces||0)*rateToMilli(p.rate)/10))}</div><Button type="button" size="icon" variant="ghost" aria-label="Remove row" onclick={()=>pieceRows.splice(i,1)}><Trash2/></Button></div>{/each}
      <Button type="button" size="sm" variant="outline" class="justify-self-start" onclick={addWorkRow}><Plus data-icon="inline-start"/>Add pieces</Button></div>
     {:else if f.type==='items'}<!-- A row can be typed in before the products are here: its picker says so, and Enter waits for what the server finds. -->
     <div class="field col-span-full"><span class="label">{f.label} (optional): the products the employee took. Pick them by name, code, QR code or purity, or scan them; one not in your products can be typed by name. Their total fills the weight.</span>{@render workProducts()}</div>
     {:else if f.key==='ratePaise'}<RateInput label={`${f.label} (₹)`} min={f.need?0.001:0} required={!!f.need} list="work-rates" bind:value={workIn.ratePaise}/>
     {:else}{const must=$derived(!!f.need)}{const step=$derived(0.001)}<label class="field"><span class="label">{f.label}{f.unit?` (${f.unit})`:''}</span><Input type="number" min={must?step:0} {step} required={must} bind:value={workIn[f.key]} onfocus={() => { if (f.type === 'grams') scaleTarget = { kind: 'work-field', key: f.key }; }}/></label>{/if}
    {/each}
   </div>
   {#if rateTips.length&&template?.fields.some(f=>f.key==='ratePaise')}<div class="flex flex-wrap items-center gap-1.5" role="group" aria-label="Suggested rates"><span class="label">Suggested rate{customer?` for ${customer.name}`:''}:</span>{#each rateTips as t (t.rate)}<Button type="button" size="sm" variant={workIn.ratePaise===t.rate?'default':'outline'} class="h-auto py-1 tabular-nums" onclick={()=>workIn.ratePaise=t.rate}>₹{t.rate}{t.own?' · their own':''}</Button>{/each}</div>{/if}
   {#if openNow}<p class="rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-sm text-amber-900">Unfinished: {waitingOn(workType)} {workType==='both'?'are':'is'} not filled in yet, so it shows at the top of Works with the days it should take, and you get a notice if it is not back by then. Fill {waitingOn(workType)} in when it comes back.</p>
   {:else}<div class="grid gap-2 sm:grid-cols-[12rem_1fr] sm:items-end"><label class="field"><span class="label">Returned on{start.open?'':' (optional)'}</span><Input type="date" aria-label="Returned on" min={start.date||undefined} max={today()} bind:value={doneDate}/></label>
    <p class="label">{start.open?'The day it came back: it teaches how many days this template’s works take.':'The day it came back, when it was given out earlier: it teaches how many days this template’s works take. Blank: entered finished, teaches nothing.'}</p></div>{/if}
  </section>
  <section class="form-card">{@render head(Workflow,'Product process','Optional. Pick a step on a product’s processes: saving the work starts it (in process). Tick Finished when this work completes it.')}
   <!-- Whether a saved work finished its step is known once the steps are here (openLate), and can be changed from then on. -->
   <div class={worksIn||newWork?'contents':'opacity-50'} inert={!worksIn&&!newWork}><ProcessLink products={works?.products??[]} loading={!!works&&!works.listed} told={works?.stepsOf(processProduct)} {employeeName} {company} metal={recordMetal} {templateId} linked={start.processId??''} bind:processId bind:productId={processProduct} bind:markDone did={workDid} own={ownNow} amountPaise={workOut?.amountPaise??0}/></div>
   {#if openNow&&markDone&&processId}<p class="text-sm text-amber-900">This work is unfinished, so its step stays in process for now; it finishes when the work is saved finished.</p>{/if}
  </section>
 {:else if kind==='wages'}
  <section class="form-card">{@render head(HandCoins,'Pay money','The payment takes off what you owe the employee. Paying more leaves it as their advance.')}
   {@render employeeField()}
   <div class="grid gap-3 sm:grid-cols-3">
    <label class="field"><span class="label">Amount (₹)</span><Input name="amountPaise" type="number" min="0" max={10000000000} step="0.01" required={!wageGiven} bind:value={wageAmount}/></label>
    <label class="field"><span class="label">Method</span><NativeSelect class="w-full" name="method" value={start.method}>{#each payMethods as m (m)}<option>{m}</option>{/each}</NativeSelect></label>
    <label class="field"><span class="label">Date</span><Input name="date" type="date" value={start.date} required/></label>
   </div>
   <div class="grid gap-3 rounded-md border p-3">
    <div><p class="font-medium">Weight given <span class="label font-normal">(optional)</span></p><p class="label">{imit?'With a rate, the weight’s worth is added to the amount.':'With a rate, the weight’s worth is added to the amount. Ticked as fine, the weight comes off the employee’s weight balance. It can be both.'}</p></div>
    <div class="grid gap-3 sm:grid-cols-3 sm:items-end">
     <label class="field"><span class="label">Weight ({wUnit})</span><Input type="number" step={unitStep(wUnit)} min={imit?0:undefined} placeholder="0.000" bind:value={wageGiven}/></label>
     <RateInput label="Rate (₹)" min="0" places={2} placeholder="Blank: weight only" bind:value={wageRate}/>
     <div class="field"><span class="label">Worth</span><output class="flex h-9 items-center font-medium tabular-nums">{wageWorth?`+ ${money(wageWorth)}`:'—'}</output></div>
    </div>
    {#if !imit}<label class="flex w-fit items-center gap-2 text-sm"><Checkbox bind:checked={wageIsFine}/>This is fine: take it off the weight balance</label>{/if}
    {#if wageWorth}<p class="text-sm">Payment in all: <strong class="tabular-nums">{money(Math.round((wageAmount||0)*100)+wageWorth)}</strong></p>{/if}
   </div>
   <label class="field"><span class="label">Notes</span><Textarea name="notes" maxlength={2000} rows={2} value={start.notes}/></label>
  </section>
 {:else}
  <!-- Expenses & Incomes: money spent or money that came in, each with its own categories. -->
  <section class="form-card">
   <div class="field"><span class="label">This is</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={flow} onValueChange={v=>{if(v!==undefined)flow=v as typeof flow}} aria-label="Expense or income">{#each [['','Expense (money paid)'],['income','Income (money received)']] as [value,label] (value)}<ToggleGroup.Item {value} class={value==='income'&&flow==='income'?'border-emerald-600':''}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
   <label class="field"><span class="label">{flow==='income'?'Income description':'Expense description'}</span><Input name="name" required minlength={2} maxlength={160} value={start.name} oninput={title}/></label>
   <div class="grid-form"><label class="field"><span class="label">Amount (₹)</span><Input name="amountPaise" type="number" min="0.01" max={10000000000} step="0.01" required value={start.amountPaise?start.amountPaise/100:undefined}/></label><label class="field"><span class="label">{flow==='income'?'Received by':'Payment method'}</span><NativeSelect class="w-full" name="method" value={start.method||'Bank transfer'}>{#each ['Bank transfer','UPI','Cash','Card','Cheque'] as m (m)}<option>{m}</option>{/each}</NativeSelect></label></div>
   <div class="grid-form"><label class="field"><span class="label">Category</span><NativeSelect class="w-full" name="category" value={start.category&&flowCats.includes(start.category)?start.category:flowCats[0]}>{#each flowCats as c (c)}<option>{c}</option>{/each}</NativeSelect></label><label class="field"><span class="label">Date</span><Input name="date" type="date" value={start.date} required/></label></div>
   <label class="field"><span class="label">Notes</span><Textarea name="notes" maxlength={2000} rows={2} value={start.notes}/></label>
  </section>
 {/if}
</form>
{#if priceAsk}<ProcessPrices {company} step={priceAsk.step} product={priceAsk.product} customerName={priceAsk.customerName} last={priceAsk.last} carried={priceAsk.carried} diff={workType==='diff'} rows={priceAsk.rows} mg={priceAsk.mg} amountPaise={priceAsk.amountPaise} start={{own:procOwn,...procPrice}} done={priceAsk.done}/>{/if}
<Dialog.Root bind:open={weightCheckOpen}>
 <Dialog.Content class="sm:max-w-md">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><Scale class="size-4"/>Check total weight</Dialog.Title>
   <Dialog.Description>Press F9 to get the live weight from the port and verify it against the real total of the invoice product table.</Dialog.Description>
  </Dialog.Header>
  <div class="grid gap-3">
   <div class="grid grid-cols-2 gap-3">
    <div class="field"><span class="label">Real total ({weightCheckUnit})</span><div class="flex h-9 items-center rounded-md border bg-muted px-3 font-medium tabular-nums">{unitWeight(netTotal, weightCheckUnit)}</div></div>
    <div class="field"><span class="label">Port weight ({weightCheckUnit})</span><div class={['flex h-9 items-center rounded-md border px-3 font-medium tabular-nums', weightCheckMatch ? 'border-emerald-500 bg-emerald-50 text-emerald-700' : portCheckError ? 'border-destructive bg-destructive/10 text-destructive' : 'bg-muted/40 text-muted-foreground']}>{portCheckMg !== null ? unitWeight(portCheckMg, weightCheckUnit) : 'Press F9'}</div></div>
   </div>
   {#if weightCheckMatch}
    <p class="flex items-center gap-1.5 rounded-md border border-emerald-200 bg-emerald-50 px-3 py-2 text-sm text-emerald-700"><CheckCircle2 class="size-4 shrink-0"/>Both weights match.</p>
   {:else if portCheckError}
    <p class="flex items-center gap-1.5 rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive" role="alert"><TriangleAlert class="size-4 shrink-0"/>{portCheckError}</p>
   {/if}
  </div>
  <Dialog.Footer class="flex-wrap justify-between gap-2 sm:justify-between">
   <Button type="button" variant="outline" onclick={fetchPortTotalWeight}><Scale data-icon="inline-start"/>Get weight (F9)</Button>
   <div class="flex gap-2">
    <Button type="button" variant="ghost" onclick={() => weightCheckOpen = false}>Cancel</Button>
    <Button type="button" onclick={confirmWeightCheck}><Check data-icon="inline-start"/>OK</Button>
   </div>
  </Dialog.Footer>
 </Dialog.Content>
</Dialog.Root>

{#if canTouch}<TouchGive bind:open={touchOpen} {lines} {picked} out={docSign>0} {store} give={giveTouch} takeBack={(i,n)=>setTests(i,(lines[i]?.tests??[]).filter((_,x)=>x!==n))}/>{/if}

<!-- This form's shortcuts (? or the Shortcuts button). -->
<Dialog.Root bind:open={shortcutsOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-md"><Dialog.Header><Dialog.Title>Shortcuts on this page</Dialog.Title><Dialog.Description>{editing?'Editing':'New'} {kindLabels[kind].one.toLowerCase()}.{#if extrasHere}{' '}Alt+Shift shortcuts show or hide the extra parts; what they hold is saved either way.{/if}</Dialog.Description></Dialog.Header>
 <dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1.5 text-sm">{#each pageKeys as [k,v] (k+v)}<dt><kbd class="rounded border bg-muted px-1.5 py-0.5 font-mono text-xs whitespace-nowrap">{k}</kbd></dt><dd>{v}{#if v.startsWith('Show or hide: ')}{const x=$derived(extraList.find(([,,l])=>v.endsWith(l))?.[0])}{#if x}<span class="label">{' · '}{extras[x]?'shown':'hidden'}</span>{/if}{/if}</dd>{/each}</dl>
</Dialog.Content></Dialog.Root>
