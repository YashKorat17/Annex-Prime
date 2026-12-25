<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { onMount, untrack } from 'svelte';
 import { Ban, BrainCircuit, CalendarClock, CircleCheck, Coins, Copy, FileDown, FlaskConical, Hourglass, MessageCircle, Network, PackageSearch, Phone, RefreshCw, Repeat, Send, ShoppingCart, Sparkles, Telescope, TrendingDown, TrendingUp, Truck, Users } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Collapsible from '$lib/components/ui/collapsible';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import AiStatisticsPanel from './AiStatisticsPanel.svelte';
 import AiPatterns from './AiPatterns.svelte';
 import DeepDive from './DeepDive.svelte';
 import { route, go } from '$lib/router.svelte';
 import { demandClasses, loadInsights, loadModels, loadReorder, segments, sendReorder, weekdays, type Insights, type Measure, type PurchaseOrder, type ReorderItem, type ReorderPlan, type ReorderSent, type Segment, type Trend, type Urgency, type ModelsReport, type AnalyticsModel } from '$lib/ai';
 import { canRead, canWrite, dateLabel, fullAi, grams, money, percent, today } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // AnnexOne AI: the server works it all out from the bills of the metal the app works in (ai.rs); this page shows it.
 // It loads when the page opens, and the reorder plan when its tab is opened or an option changes — nothing loads on hover.
 // The AI page (AiBoard) shows this under its Demand & reorder tab with only those models (only), their tab in ?sub=.
 let {store,only}:{store:WorkspaceStore;only?:string[]}=$props();
 const tabs=[['overview','Overview',Sparkles],['statistics','Statistics & Profit',Coins],['deepdive','Deep Dive',Telescope],['forecast','Sales & Profit Forecast',CalendarClock],['demand','Demand',TrendingUp],['patterns','Patterns',Repeat],['reorder','Reordering',ShoppingCart],['customers','Customers',Users],['models','Models',FlaskConical]] as const;
 type Tab=(typeof tabs)[number][0];
 // Every model for root and the people root lets in (root console); for everyone else the page is Statistics: Statistics &
 // Profit, Deep Dive, Demand and Customers, and the server sends no more than those (ai.rs statisticsOnly).
 let full=$derived(fullAi(store.user));
 // Who buys comes only to a role that opens customers and retail bills (server: get_ai_insights).
 let shownTabs=$derived((full?tabs:tabs.filter(t=>t[0]==='statistics'||t[0]==='deepdive'||t[0]==='demand'||(t[0]==='customers'&&(['customers','retail'] as const).every(k=>canRead(store.user?.role??'',k))))).filter(t=>!only||only.includes(t[0])));
 let home=$derived<Tab>(only?(shownTabs[0]?.[0]??'demand'):full?'overview':'statistics');
 let tab=$derived<Tab>((shownTabs.find(t=>t[0]===route.query.get(only?'sub':'tab'))?.[0])??home);
 const open=(t:Tab)=>go(only?`/ai?tab=models${t===home?'':`&sub=${t}`}`:`/ai${t===home?'':`?tab=${t}`}`,true);
 const few=8;
 let all=$state<Record<string,boolean>>({});
 const cap=<T,>(key:string,list:T[])=>all[key]?list:list.slice(0,few);

 let ai=$state<Insights|null>(null);let loading=$state(false);let failed=$state('');
 async function load(fresh=false){loading=true;failed='';try{ai=await loadInsights(store.metal,fresh)}catch(e){failed=(e as Error).message}finally{loading=false}}
 onMount(()=>{void load()});
 // The server works the page out again a little after the books change and says so (live area "intel"): reload, from its cache.
 let seenIntel=untrack(()=>store.changes.intel??0);
 $effect(()=>{const n=store.changes.intel??0;if(n!==seenIntel){seenIntel=n;untrack(()=>void load())}});

 // The forecast in the measure and series (sales or profit) chosen; fine only for a metal with touch.
 let forecastKind=$state<'sales'|'profit'>('sales');
 let measure=$state<Measure>('amount');
 let measures=$derived<[Measure,string][]>(forecastKind==='profit'?(ai?.imitation?[['amount','Amount']]:[['amount','Amount'],['fine','Fine']]):ai?.imitation?[['amount','Amount'],['weight','Weight']]:[['amount','Amount'],['weight','Weight'],['fine','Fine']]);
 let activeMeasure=$derived<Measure>(measures.some(([m])=>m===measure)?measure:'amount');
 let forecast=$derived(ai?.forecast?(forecastKind==='profit'?(ai.profitForecast?.[activeMeasure==='fine'?'fine':'amount']??ai.profitForecast?.amount??ai.forecast.amount):(ai.forecast[activeMeasure]??ai.forecast.amount)):null);
 let selling=$derived((ai?.demand??[]).filter(d=>d.perDay>0));
 let groups=$derived(ai?.groups??[]);
 let people=$derived(ai?.customers);
 // Customers in amount or in fine (the fine they bought), as the business keeps its books.
 let side=$state<'amount'|'fine'>('amount');
 let activeSide=$derived<'amount'|'fine'>(ai?.imitation?'amount':side);
 let segment=$state<''|Segment>('');let who=$state('');
 let customers=$derived((people?.list??[]).filter(c=>(!segment||c[activeSide].segment===segment)&&(!who.trim()||`${c.name} ${c.phone}`.toLowerCase().includes(who.trim().toLowerCase()))));
 let due=$derived((people?.list??[]).filter(c=>c.due).sort((a,b)=>a.nextDate.localeCompare(b.nextDate)));
 let atRisk=$derived((people?.list??[]).filter(c=>c[activeSide].segment==='atRisk'||c[activeSide].segment==='cantLose'));

 const pct=(x:number)=>`${Math.round(x*100)}%`;
 const show=(v:number,m:Measure=activeMeasure)=>m==='amount'?money(Math.round(v)):grams(Math.round(v));
 const showRange=(r:{low:number;high:number})=>`${show(r.low)} – ${show(r.high)}`;
 const value=(v:number)=>activeSide==='amount'?money(Math.round(v)):`${grams(Math.round(v))} fine`;
 const lasts=(days:number|null)=>days===null?'—':days<1?'Under a day':`${Math.floor(days)} day${Math.floor(days)===1?'':'s'}`;
 const trendWords:Record<Trend,string>={rising:'Rising',falling:'Falling',steady:'Steady',new:'New demand','':''};
 const nextSale=(d:{nextIn:number|null})=>d.nextIn===null?'Unlikely soon':d.nextIn===0?'Due now':`In about ${d.nextIn} day${d.nextIn===1?'':'s'}`;
 const ago=(days:number)=>days===0?'Today':days===1?'Yesterday':`${days} days ago`;
 const tel=(p:string)=>`tel:${p.replace(/[^\d+]/g,'')}`;
 const wa=(p:string)=>{const d=p.replace(/\D/g,'');return `https://wa.me/${d.length===10?'91'+d:d}`};
 const pValue=(p:number)=>p<0.001?'p < 0.001':`p = ${p.toFixed(3)}`;

 // The briefing: the few things worth knowing today, in words.
 let briefing=$derived.by(()=>{const out:{text:string;tab:Tab}[]=[];if(!ai?.forecast)return out;const f=ai.forecast.amount;
  if(f.ready){const c=f.change;out.push({tab:'forecast',text:`Expect about ${money(Math.round(f.next30.value))} of ${store.metal.toLowerCase()} sales in the next 30 days${c!==null?`, ${Math.abs(Math.round(c*100))}% ${c>=0?'more':'less'} than the pace of the last 30`:''}${f.early?' (an early estimate from your first days of sales)':''}.`})}
  const pf=ai.profitForecast?.amount;
  if(pf?.ready){const pc=pf.change;out.push({tab:'statistics',text:`Expected rupee profit over the next 30 days is about ${money(Math.round(pf.next30.value))}${pc!==null?` (${pc>=0?'+':''}${Math.round(pc*100)}% vs last 30 days)`:''}.`})}
  if(f.ready&&f.trend.p<0.1)out.push({tab:'forecast',text:`Weekly sales are ${f.trend.slope>0?'rising':'falling'} by about ${Math.abs(Math.round(f.trendShare*100))}% of a usual week each week (${pValue(f.trend.p)}).`});
  const week=selling.filter(d=>d.prob7>=0.5);
  if(week.length)out.push({tab:'demand',text:`${week.length} product${week.length===1?' is':'s are'} likely to sell this week, led by ${week.slice(0,3).map(d=>d.name).join(', ')}.`});
  const rising=selling.filter(d=>d.trend==='rising');
  if(rising.length)out.push({tab:'demand',text:`${rising.length} product${rising.length===1?' is':'s are'} selling faster, such as ${rising.slice(0,2).map(d=>d.name).join(' and ')}.`});
  if(due.length)out.push({tab:'customers',text:`${due.length} customer${due.length===1?' is':'s are'} due to buy again soon; ${atRisk.length} regular${atRisk.length===1?'':'s'} ${atRisk.length===1?'has':'have'} gone quiet.`});
  const best=f.weekday.indexOf(Math.max(...f.weekday));
  if(f.weekday.some(v=>v>0))out.push({tab:'forecast',text:`${weekdays[best]} is your busiest day of the week.`});
  // From the analytics engine, each once its model runs.
  const e=ai.engine;
  if(e?.regime)out.push({tab:'models',text:`Sales are in a ${e.regime.state} spell, ${e.regime.runDays} day${e.regime.runDays===1?'':'s'} so far; tomorrow has a ${pct(e.regime.busyTomorrow)} chance of being busy.`});
  if(e?.rate)out.push({tab:'models',text:`The fine rate today is about ${money(e.rate.now)} a gram (± ${money(Math.round(1.6449*e.rate.nowSd))}), ${money(e.rate.ahead)} in a week.`});
  const pay=ai.customers.pay;
  if(pay&&pay.openDue>0)out.push({tab:'customers',text:`Credit bills are paid in about ${Math.round(pay.median)} days; of ${money(pay.openDue)} owed, about ${money(pay.collect30)} should come in over the next 30 days.`});
  for(const m of e?.matches??[])out.push({tab:'models',text:`${m.payment} from ${m.customer} (${m.by==='fine'?grams(m.fineMg??0)+' fine':money(m.paise??0)}) exactly pays ${m.invoices.join(' + ')}: link it to close them.`});
  return out});

 // The forecast chart: the last 26 weeks and the next 13, by week, so single big days do not hide the trend.
 let weeks=$derived.by(()=>{if(!forecast)return [];const h=forecast.history,past=[] as {label:string;actual?:number;forecast?:number;low?:number;high?:number}[];
  for(let i=h.length%7;i<h.length;i+=7){const part=h.slice(i,i+7);past.push({label:part[0].date,actual:part.reduce((s,p)=>s+p.value,0)})}
  const ahead=[] as typeof past;for(let i=0;i+7<=Math.min(91,forecast.days.length);i+=7){const part=forecast.days.slice(i,i+7),v=part.reduce((s,p)=>s+p.value,0),spread=Math.sqrt(part.reduce((s,p)=>s+((p.high??p.value)-p.value)**2,0));ahead.push({label:part[0].date,forecast:v,low:Math.max(0,v-spread),high:v+spread})}
  return [...past,...ahead]});
 let hover=$state(-1);
 const nice=(v:number)=>{const p=10**Math.floor(Math.log10(v));return [1,2,2.5,5,10].map(k=>k*p).find(k=>k>=v)!};
 let top=$derived(nice(Math.max(1,...weeks.map(w=>Math.max(w.actual??0,w.high??0)))));
 const W=800,H=220;
 const x=(i:number)=>weeks.length>1?i/(weeks.length-1)*W:W/2;
 const y=(v:number)=>H-Math.max(0,v)/top*H;
 let split=$derived(weeks.findIndex(w=>w.forecast!==undefined));
 let actualPath=$derived(weeks.map((w,i)=>w.actual!==undefined?`${x(i)},${y(w.actual)}`:'').filter(Boolean).join(' '));
 let forecastPath=$derived(split<0?'':[...(split>0&&weeks[split-1].actual!==undefined?[`${x(split-1)},${y(weeks[split-1].actual!)}`]:[]),...weeks.slice(split).map((w,i)=>`${x(split+i)},${y(w.forecast!)}`)].join(' '));
 let band=$derived(split<0?'':[...weeks.slice(split).map((w,i)=>`${x(split+i)},${y(w.high!)}`),...weeks.slice(split).map((w,i)=>`${x(split+i)},${y(w.low!)}`).reverse()].join(' '));
 const axis=(v:number)=>activeMeasure==='amount'?new Intl.NumberFormat('en-IN',{style:'currency',currency:'INR',notation:'compact',maximumFractionDigits:1}).format(v/100):`${Math.round(v/1000).toLocaleString('en-IN')} g`;
 function track(e:MouseEvent){const box=(e.currentTarget as HTMLElement).getBoundingClientRect();hover=Math.round((e.clientX-box.left)/box.width*(weeks.length-1))}
 const monthName=(ym:string)=>new Intl.DateTimeFormat('en-IN',{month:'short',year:'2-digit',timeZone:'UTC'}).format(new Date(ym+'-01T00:00:00Z'));
 let monthTop=$derived(nice(Math.max(1,...(forecast?.months??[]).map(m=>Math.max(m.actual??0,m.high??m.forecast??0)))));
 let dayTop=$derived(Math.max(1,...(forecast?.weekday??[0])));

 // ---------- Reordering ----------
 let lead=$state(7);let cover=$state(30);let service=$state(95);
 let plan=$state<ReorderPlan|null>(null);let planning=$state(false);let planError=$state('');
 async function makePlan(){planning=true;planError='';try{plan=await loadReorder(store.metal,{lead:Math.min(120,Math.max(1,Number(lead)||7)),cover:Number(cover),service:Number(service)});picked=plan.items.filter(r=>r.qty>0&&r.vendor).map(r=>r.id)}catch(e){planError=(e as Error).message}finally{planning=false}}
 // The plan loads the first time its tab opens (a click), then again only when an option is changed.
 $effect(()=>{if(tab==='reorder'&&!plan&&!planning&&!planError)void makePlan()});
 let toOrder=$derived((plan?.items??[]).filter(r=>r.qty>0));
 let planned=$derived((plan?.items??[]).filter(r=>r.urgency==='planned'));
 let over=$derived((plan?.items??[]).filter(r=>r.urgency==='over'));
 let picked=$state<string[]>([]);
 // The supplier of each line: the best-margin one unless another was chosen.
 let chosenVendor=$state<Record<string,string>>({});
 const vendorOf=(r:ReorderItem)=>(r.vendors??[]).find(v=>v.id===(chosenVendor[r.id]||r.vendor?.id))??null;
 const orderQty=(r:ReorderItem)=>r.qty||r.planQty;
 let writable=$derived(canWrite(store.user?.role??'','orders'));
 const urgencyWords:Record<Urgency,string>={now:'Order now',soon:'Order soon',planned:'Planned',ok:'Enough',over:'Overstocked',idle:'No demand'};
 const leadWords=(l:{days:number;sigma:number;n:number;source:string})=>`${Math.round(l.days)} day${Math.round(l.days)===1?'':'s'}${l.sigma?` ± ${Math.round(l.sigma)}`:''}`;
 const leadSource=(l:{n:number;source:string})=>l.source==='supplier'?`From ${l.n} of this supplier's orders`:l.source==='company'?`From ${l.n} past purchase orders`:'Your default: no purchase order has arrived yet';
 // The purchase orders the ticked lines make: one for each supplier, each line split by the purity mix.
 let orders=$derived.by(()=>{const by=new Map<string,{vendor:string;onAes:boolean;aesName:string;lines:{productId:string;name:string;touchBps:number;weightMg:number}[]}>();
  for(const r of plan?.items??[]){if(!picked.includes(r.id))continue;const v=vendorOf(r);const qty=orderQty(r);if(!v||!qty)continue;
   const row=by.get(v.id)??{vendor:v.name,onAes:v.onAes,aesName:v.aesName,lines:[]};
   const parts=r.purity.length?r.purity.filter(p=>p.weightMg>0):[{touchBps:0,share:1,weightMg:qty}];
   for(const p of parts)row.lines.push({productId:r.id,name:r.name,touchBps:p.touchBps,weightMg:p.weightMg});by.set(v.id,row)}
  return [...by].map(([vendorId,o])=>({vendorId,...o}))});
 let confirming=$state(false);let sending=$state(false);let sent=$state<ReorderSent[]>([]);
 async function send(){sending=true;try{const body:PurchaseOrder[]=orders.map(o=>({vendorId:o.vendorId,lines:o.lines.map(l=>({productId:l.productId,touchBps:l.touchBps,weightMg:l.weightMg}))}));
  const reply=await sendReorder(store.metal,body);sent=reply.data;toast.success(reply.message);confirming=false;picked=[];void store.refresh().catch(()=>{});await makePlan()}catch(e){toast.error((e as Error).message)}finally{sending=false}}
 function reorderCSV(){const rows=[['Product','Code','Group','When','Order by','Stock (g)','Open orders (g)','On order (g)','Sells a day (g)','Trend','Lead time (days)','Reorder point (g)','Order (g)','Purity','Supplier','On AES','Margin (₹/g)'],...(plan?.items??[]).filter(r=>orderQty(r)>0).map(r=>{const v=vendorOf(r);return [r.name,r.code,r.group,urgencyWords[r.urgency],r.orderBy,(r.stock/1000).toFixed(3),(r.committed/1000).toFixed(3),(r.onOrder/1000).toFixed(3),(r.daily/1000).toFixed(3),trendWords[r.trend],r.lead.days.toFixed(1),(r.point/1000).toFixed(3),(orderQty(r)/1000).toFixed(3),r.purity.map(p=>`${percent(p.touchBps)} ${(p.weightMg/1000).toFixed(3)} g`).join('; '),v?.name??'',v?.onAes?'Yes':'',v?.margin!=null?(v.margin/100).toFixed(2):'']})];
  const csv=rows.map(r=>r.map(v=>`"${typeof v==='string'&&/^[=+@\-\t\r]/.test(v)&&!/^-?[\d.]+$/.test(v)?"'":''}${String(v??'').replaceAll('"','""')}"`).join(',')).join('\r\n');
  const a=Object.assign(document.createElement('a'),{href:URL.createObjectURL(new Blob(['﻿'+csv],{type:'text/csv'})),download:`reorder-${store.metal.toLowerCase()}-${today()}.csv`});a.click();setTimeout(()=>URL.revokeObjectURL(a.href),2000)}
 async function copyList(){try{await navigator.clipboard.writeText(toOrder.map(r=>`${r.name}${r.code?` (${r.code})`:''}: ${grams(r.qty)}${r.purity.length?` — ${r.purity.map(p=>`${percent(p.touchBps)} ${grams(p.weightMg)}`).join(', ')}`:''}${vendorOf(r)?` from ${vendorOf(r)!.name}`:''}`).join('\n'));toast.success('Order list copied')}catch{toast.error('Could not copy')}}

 // The analytics engine (Models tab): loads when the tab opens, and again when the server says it worked out a new report
 // for changed books (live area "intel") or everything changed (a restore). fresh works it out again now.
 let models=$state<ModelsReport|null>(null);let modelsBusy=$state(false);let modelsError=$state('');let modelsOpened=$state(false);
 async function loadEngine(fresh=false){modelsBusy=true;modelsError='';try{models=await loadModels(store.metal,fresh)}catch(e){modelsError=(e as Error).message}finally{modelsBusy=false}}
 $effect(()=>{if(tab==='models'&&!modelsOpened){modelsOpened=true;untrack(()=>void loadEngine())}});
 $effect(()=>{void store.changes.intel;void store.changes.all;if(untrack(()=>modelsOpened))untrack(()=>void loadEngine())});
 let running=$derived((models?.models??[]).filter(m=>m.status==='active'||m.status==='failed'));
 let waitingModels=$derived((models?.models??[]).filter(m=>m.status==='waiting').sort((a,b)=>b.progress-a.progress));
 let neverModels=$derived((models?.models??[]).filter(m=>m.status==='never'));
 let profileTiles=$derived<[string,string][]>(models?[['Days of history',String(models.profile.historyDays)],['Days with a sale',String(models.profile.saleDays)],['Bills',String(models.profile.bills)],['Customers who bought',String(models.profile.customers)],['Fine-rate readings',String(models.profile.rateReadings)],['Paid bills timed',String(models.profile.paidBills)]]:[]);
 const computedWords=(r:ModelsReport)=>`${r.cached?'From the cache, worked out':'Worked out'} ${new Date(r.computedAt).toLocaleString('en-IN',{dateStyle:'medium',timeStyle:'short'})} in ${(r.ms/1000).toFixed(1)} s`;
 const covers=(m:AnalyticsModel)=>m.covers.join(' · ');

 // What the numbers mean: a closed section at the foot of every tab, one line for each number the tab shows.
 type Meaning=[string,string][];
 const range8='the range that holds 8 in 10 likely outcomes';
 const meanings:Record<Tab,Meaning>={
  overview:[
   ['Today\'s briefing','The few things worth knowing today, worked out from your bills. Click a line to open its tab. Lines on spells, the fine rate and payments come from the analytics engine once it has the data.'],
   ['Quiet · normal · busy spell','The sales regime today by a hidden Markov model, how many days it has lasted, and the chance tomorrow is busy.'],
   ['Fine rate today','Between the days a bill recorded it, by a Gaussian process; ± holds 9 in 10 outcomes.'],
   ['Exactly pays','A payment received without a bill named whose amount equals a set of that customer\'s open invoices.'],
   ['Next 30 days','Sales with tax expected over the next 30 days. "Likely" is '+range8+'. "Early estimate": under two weeks of sales, so the average day so far is carried forward.'],
   ['Likely to sell this week','Products with at least a 1 in 2 chance of selling at least once in the next 7 days.'],
   ['Due to buy','Customers whose usual gap between visits says they should buy within the next two weeks, or are overdue.'],
   ['Forecast accuracy','How close the forecast came on the last 4 weeks when they were hidden from it: 100% less the average error as a share of sales. Shown after 12 weeks of sales.'],
  ],
  forecast:[
   ['Amount · Weight · Fine','What is forecast: bill amounts with tax, net weight, or fine (the pure metal, from touch and wastage).'],
   ['Next 7 / 30 / 90 days','The forecast total for those days, with '+range8+'.'],
   ['% on the last 30 days','The next 30 days against the pace of the last 30: +10% means 10% more.'],
   ['Accuracy','How close the forecast came on the last 4 weeks held back from it (100% less the average error). Needs 12 weeks of sales.'],
   ['Weekly sales and forecast','Past weeks show what sold; coming weeks show the forecast and its likely range (8 in 10 outcomes).'],
   ['By month','This month is what sold so far plus the forecast for the rest; later months are forecast. Checked patterns (months of the year, weeks of the month, festivals: see Patterns) shape it once they pass their checks.'],
   ['By day of the week','Average sales a day on each weekday over the last six months.'],
   ['The models','Each model\'s share of the forecast, larger for the one that erred least on the held-back weeks. "Off by" is its average error a day. SARIMA and Kalman filter come from the analytics engine and join after 8 and 3 weeks of sales.'],
   ['Trend and p','In the briefing: weekly sales rising or falling, tested by Mann-Kendall. p is the chance such a trend is luck; below 0.1 it counts.'],
  ],
  demand:[
   ['Likely to sell this week','Products with at least a 1 in 2 chance of a sale in the next 7 days.'],
   ['Expected next 30 days','Net weight all products are expected to sell in 30 days, trend included.'],
   ['Rising · Falling','Products whose weekly sales trend is real, not luck (Mann-Kendall), or that started selling lately ("New demand").'],
   ['This week · This month','The chance of at least one sale within 7 days and within 30 days.'],
   ['Next sale','When the next sale is most likely, from the product\'s usual gap between sale days. "Last" is its last sale.'],
   ['Next 30 days','The weight it is expected to sell in 30 days.'],
   ['Pattern','Smooth: sells often in similar amounts. Erratic: often, in very different amounts. Now and then: rarely, similar amounts. Lumpy: rarely and uneven. Below it, the method that forecasts it. ADI (on hover) is the average days between sales, CV² how much amounts vary.'],
   ['Regular rhythm','A product whose weekly pattern of selling and not selling is short and repeating (Berlekamp–Massey), with whether it should sell next week. Hover for the weeks and how often its calls came true. Needs 16 weeks.'],
   ['Sold 30 / 90 days','Weight sold in the last 30 days, and below it the last 90.'],
   ['Stock lasts','Days the stock lasts at the forecast pace. "Out of stock" when none is left.'],
   ['By product group','The same per group: products selling, expected weight in 30 days, stock, and how many of its products are rising.'],
   ['Target stock','The share of stock this group should hold by Black–Litterman, blending what you hold now with the last 90 days\' sales, trusting the sales as far as the group\'s weeks allow. Below: the share now, and the weight to add or cut for the same total. Needs 8 weeks and 3 groups.'],
  ],
  patterns:[
   ['Used · No clear effect · Error · Learning','Each pattern is learnt from older days and tried on newer days it never saw, against the same prediction without it. Used: it made those predictions better, so the forecast and the product demand take it in. No clear effect or Error (it made them worse): not used. Learning: too little history to check yet.'],
   ['Days of the week','Each weekday against an average day. The forecast models follow this rhythm themselves, so it is shown and steadies the other checks.'],
   ['Weeks of the month','Salary days (1st–5th), the middle and the month’s end, against an average day.'],
   ['Months of the year','Each month against a straight line through your sales, so growth is not read as season. Learnt from 13 months and checked on the 2 after.'],
   ['Festivals','Dhanteras and Diwali, Akshaya Tritiya, Navratri, Karva Chauth, Raksha Bandhan and Gudi Padwa by the calendar: each day around them against the four weeks before, learnt from earlier years and checked on the latest. A festival seen once waits for the next.'],
   ['Error it removed','How much smaller the average error a day was with the pattern on the check days. Below 0: it made them worse.'],
   ['Unusual days held to a cap','A day over 8 times your usual sale day (festivals excepted) is held to that while measuring, so one large order does not make its weekday or month look busy.'],
   ['Checks, last 90 days','Every day’s check is kept in the statistics database: how often the pattern passed, failed, or showed no clear effect.'],
  ],
  reorder:[
   ['Order enough for','Days an order should last once it arrives (cover).'],
   ['Never run out on','The service level: on how many days in 10, 20 or 100 stock should not run out before the order arrives. Higher holds more safety stock.'],
   ['Order now','Stock would run out before a new order could arrive.'],
   ['Order soon','Stock is at or below the reorder point: demand during the lead time plus safety stock.'],
   ['Planned','The day to order falls within the next 30 days.'],
   ['Lead time','Days from a purchase order to its arrival, from your own past orders; ± is how much it varies. Your default until an order has arrived.'],
   ['1 · Demand','What the product sells a day at the forecast pace, and its trend.'],
   ['2 · Lead time','The chosen supplier\'s days to deliver.'],
   ['3 · Supplier','Who to order from: who you usually order from, else the best margin (₹ a gram between their price and yours). AES: they get the order on AnnexOne.'],
   ['4 · Purity','The touch mix to order, from what customers buy lately and what you ordered before.'],
   ['5 · Stock-out','The day stock, less open customer orders, runs out; "order by" is that day less the lead time.'],
   ['Order','The weight to order: demand over the lead time and cover days at the service level, less stock and what is already on order.'],
   ['Learned','A weekly rule learned by Q-learning in a simulator of this product\'s own weekly sales at your service level: refill up to the first weight when stock is at or under the second. A second opinion beside the plan; hover for the textbook base-stock level. Needs 12 weeks.'],
   ['Overstocked','More than six months of stock at the present pace: money held in metal.'],
  ],
  customers:[
   ['Amount · Fine','Customers valued by what they spent, or by the fine they bought.'],
   ['Buyers','Account customers and retail buyers known by phone who bought.'],
   ['Come back','The share who bought on two days or more.'],
   ['Usual gap','The middle number of days between visits, for those who return.'],
   ['Next 12 months','What these buyers are expected to bring in over 12 months (BG/NBD for how often, Gamma-Gamma for how much).'],
   ['Segment','From scores of 1–5 by fifths for how lately, how often and how much they buy: Champions buy often, lately and much; Lost have not come for long. Hover a segment for its meaning and what to do.'],
   ['Visits · Average visit','Days with a purchase, and the average spent (or fine bought) on such a day.'],
   ['Still buying','The chance the customer is still a customer (BG/NBD), from how often they bought and how long they have been away.'],
   ['Buys in 30 days','The chance they buy in the next 30 days, by gradient-boosted trees trained on your own past weeks. Needs 120 days of history.'],
   ['Buy prediction (AUC)','How well those chances ranked customers on the latest weeks, held back from training: 0.5 a coin toss, 1 perfect.'],
   ['Paid in','The middle number of days credit bills take to be paid (Metropolis–Hastings), counting open bills as still waiting; with the share paid within 30 days. Needs 5 paid bills.'],
   ['Coming in, 30 days','What the open bills should bring in over the next 30 days, from how long bills take.'],
   ['Due to buy again','"Every N days" is their usual gap; overdue customers come first.'],
   ['Bought together','Bills: how many bills had both groups. × chance (lift): how many times more often they share a bill than if unrelated. % of the time: of the bills with the first, the share that also had the second.'],
  ],
  models:[
   ['Running · Waiting · Never apply','Running models had the data they need. Waiting ones switch on by themselves once your books reach it. Never-apply ones need a structure business books do not have.'],
   ['Days of history','From your first bill or purchase of this metal to yesterday, up to two years.'],
   ['Fine-rate readings','Days a retail bill or a fine cut recorded the fine rate.'],
   ['Paid bills timed','Credit bills with a known payment date (counter sales paid the same day are left out).'],
   ['Progress bar','How far your books are towards what the model needs, by its least-met need.'],
   ['Intervals (80%, 90%, 95%)','The range that holds that share of likely outcomes.'],
   ['p-value','The chance a pattern is luck: below 0.05 it is taken as real.'],
   ['Skill over last week\'s repeat','How much smaller the model\'s error was than repeating the same weekday of last week, on the last 28 days it never saw. Below 0: worse.'],
   ['AUC','How well customers are ranked by chance to buy: 0.5 is a coin toss, 1 perfect.'],
   ['VaR (95%)','A loss exceeded only 1 time in 20; expected shortfall is the average loss beyond it.'],
   ['R̂','Below about 1.05 the sampler\'s two chains agree, so its answer can be trusted.'],
   ['ms · cache','Time each model took. "From the cache": kept in Redis and worked out again when your books change.'],
  ],
  deepdive:[
   ['Worked out in the background','Each half day the server works the Deep Dive out from your bills and keeps it; the page reads what is kept. The festival calendar and the news are read once a day.'],
   ['Repeat orders','A customer who bought the same product at the same touch at least twice. The usual gap is the median days between orders; steady says how alike the gaps are. Late: past the usual gap.'],
   ['MCX price and demand','Your sales on days after MCX fell 2% or more over a week, held, or rose 2% or more, against an ordinary open day. Elasticity: how much weekly sales change for a 1% higher price, with the trend of both taken out.'],
   ['Buying on dips','Sales in the 5 days after MCX fell 1.5% or more in a day, against an ordinary day.'],
   ['Festivals','Sales in each festival\'s days against the 4 weeks before it, averaged over the years seen; the dates come from the India holiday calendar.'],
   ['News','Every word of every headline (gold, markets, business, politics, India and world) is weighed by how far MCX moved the next day beyond its usual move, after the days it was in the news. Hit rate: how often the day\'s news had the next move right over the last 60 news days.'],
  ],
  statistics:[
   ['Date range (1m · 2m · 6m)','Filters sales, profit, top products, top customers, product groups, and prediction error history across the chosen window.'],
   ['General vs product defaults','Profit uses product-wise rates and wastages first; where a product has none, your General defaults for the metal fill in so profit stays accurate.'],
   ['Statistics database','Stores every sales, profit, demand, reorder and customer prediction in the statistics database so outcomes can be verified later.'],
   ['Achievements & errors','Once a prediction target date passes, actual ledger data is compared against the stored forecast and interval.'],
   ['Self-correction & patterns','Historical ratios of actual to predicted outcomes adjust future forecasts within bounded limits, while weekday, monthly cycle, and seasonal patterns highlight recurring business behavior.'],
  ],
 };
 const steps=['Demand and trend: what each product sells, its class, and whether the trend is real (Mann-Kendall).','Lead time: how long your purchase orders took to arrive, by supplier.','Supplier: who you usually order it from (your past purchase orders), else who sold it to you for the best margin; one on AnnexOne gets the order on AES.','Purity and quantity: the touches customers buy lately blended with the touches you ordered before; your usual order size when demand takes it.','Stock-out: when stock less open orders runs out at the forecast pace, and the day to order before it.','Send: the ticked lines go as purchase orders, one for each supplier.'];
</script>

{#snippet head(Icon:typeof Users,title:string,note:string)}<div class="flex items-start gap-2.5"><Icon class="mt-0.5 size-4 shrink-0"/><div><h2 class="font-semibold">{title}</h2><p class="label">{note}</p></div></div>{/snippet}
{#snippet more(key:string,total:number)}{#if total>few}<Button variant="ghost" class="label h-auto w-full rounded-none border-t px-4 py-2 font-normal hover:text-black" onclick={()=>all[key]=!all[key]}>{all[key]?'Show fewer':`Show all ${total}`}</Button>{/if}{/snippet}
{#snippet tile(label:string,value:string,sub:string)}<div class="min-w-0 rounded-lg border p-4"><div class="label">{label}</div><div {@attach fit} class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{value}</div><div class="label mt-1">{sub}</div></div>{/snippet}
{#snippet trend(t:Trend,p:number)}{#if t}<span class={['inline-flex items-center gap-1 text-xs',t==='falling'?'text-muted-foreground':'font-medium']} title={t==='rising'||t==='falling'?`Mann-Kendall ${pValue(p)}`:undefined}>{#if t==='falling'}<TrendingDown class="size-3.5"/>{:else}<TrendingUp class="size-3.5"/>{/if}{trendWords[t]}</span>{/if}{/snippet}
{#snippet meaning(t:Tab)}<Collapsible.Root class="rounded-lg border px-4 py-3"><Collapsible.Trigger class="w-full cursor-pointer text-left font-medium">What the numbers mean</Collapsible.Trigger><Collapsible.Content><dl class="mt-3 grid gap-x-4 gap-y-2 text-sm sm:grid-cols-[minmax(0,14rem)_minmax(0,1fr)]">{#each t==='statistics'&&!full?meanings[t].slice(0,2):meanings[t] as [term,text] (term)}<dt class="font-medium">{term}</dt><dd class="label">{text}</dd>{/each}</dl></Collapsible.Content></Collapsible.Root>{/snippet}
{#snippet empty(text:string)}<p class="label px-4 py-3">{text}</p>{/snippet}
{#snippet toggle(list:[string,string][],current:string,pick:(v:string)=>void,label:string)}<ToggleGroup.Root type="single" variant="outline" size="sm" value={current} onValueChange={v=>{if(v)pick(v)}} aria-label={label}>{#each list as [v,text] (v)}<ToggleGroup.Item value={v}>{text}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{/snippet}

<div class="grid gap-6">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <p class="label flex max-w-3xl items-start gap-2"><BrainCircuit class="mt-0.5 size-4 shrink-0"/>{#if full}AnnexOne AI works on your {store.metal.toLowerCase()} bills on your own server: forecasting models, demand classes, trend tests and customer models. It is a guide; check before you act.{:else}Your {store.metal.toLowerCase()} sales and profit, what each product sells, and your customers, worked out from your bills. It is a guide; check before you act.{/if}</p>
  <Button variant="outline" size="sm" disabled={loading} onclick={()=>load(true)}><RefreshCw data-icon="inline-start" class={loading?'animate-spin':''}/>{loading?'Working…':'Work it out again'}</Button>
 </div>
 <Tabs.Root value={tab} onValueChange={v=>{if(v)open(v as Tab)}}>
  <Tabs.List class="no-scrollbar w-full justify-start overflow-x-auto" aria-label={full?'AI insights':'Statistics'}>
   {#each shownTabs as [t,label,Icon] (t)}<Tabs.Trigger value={t} class="shrink-0"><Icon class="size-4"/>{label}</Tabs.Trigger>{/each}
  </Tabs.List>
 </Tabs.Root>

 {#if failed&&!ai&&tab!=='models'}<div class="grid justify-items-center gap-3 rounded-lg border px-4 py-10 text-center"><p class="font-medium">The insights could not be worked out</p><p class="label">{failed}</p><Button variant="outline" onclick={()=>load()}>Try again</Button></div>
 {:else if !ai&&tab!=='reorder'&&tab!=='models'}<p class="label rounded-lg border px-4 py-10 text-center">{full?'Working out the models on your bills…':'Working out your statistics…'}</p>
 {:else if tab==='overview'&&ai&&forecast}
  <section class="rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Sparkles,'Today\'s briefing','What the models see in your bills, most useful first.')}</div>
   <ul>{#each briefing as b,i (i)}<li class="border-b last:border-0"><button type="button" class="flex w-full items-start gap-3 px-4 py-3 text-left hover:bg-muted" onclick={()=>open(b.tab)}><span class="label tabular-nums">{i+1}</span><span class="flex-1">{b.text}</span><span class="label shrink-0">Open</span></button></li>{:else}<li>{@render empty('Not enough bills yet. Insights start after your first full day of sales.')}</li>{/each}</ul>
  </section>
  <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-5">
   {@render tile('Next 30d sales',ai.forecast.amount.ready?money(Math.round(ai.forecast.amount.next30.value)):'—',ai.forecast.amount.ready?`${ai.forecast.amount.early?'Early estimate · ':''}Likely ${money(Math.round(ai.forecast.amount.next30.low))} – ${money(Math.round(ai.forecast.amount.next30.high))}`:'Needs a full day of sales')}
   {@render tile('Next 30d profit',ai.profitForecast?.amount?.ready?money(Math.round(ai.profitForecast.amount.next30.value)):'—',ai.profitForecast?.amount?.ready?`Likely ${money(Math.round(ai.profitForecast.amount.next30.low))} – ${money(Math.round(ai.profitForecast.amount.next30.high))}`:'Set product or general rates')}
   {@render tile('Likely to sell this week',String(selling.filter(d=>d.prob7>=0.5).length),'Products, 1 in 2 chance or better')}
   {@render tile('Due to buy',String(due.length),'Customers, next two weeks')}
   {@render tile('Forecast accuracy',ai.forecast.amount.accuracy!==null?pct(ai.forecast.amount.accuracy):'—',ai.forecast.amount.accuracy!==null?'On the last 4 weeks, held back':'Needs 12 weeks of sales')}
  </div>
  {#if ai.patterns?.items?.length}
   <section class="rounded-lg border">
    <div class="flex flex-wrap items-center justify-between gap-2 border-b px-4 py-3">
     {@render head(Sparkles,'Patterns from past data','Recurring weekday, monthly, seasonal, product, and prediction-error patterns.')}
     <Button variant="outline" size="sm" onclick={()=>open('statistics')}>Open Statistics &amp; Profit</Button>
    </div>
    <div class="grid gap-3 p-4 sm:grid-cols-2 lg:grid-cols-3">
     {#each ai.patterns.items.slice(0,6) as p (p.id)}
      <div class="rounded-lg border p-3">
       <div class="flex items-start justify-between gap-2"><span class="font-medium">{p.title}</span>{#if p.metric}<span class="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs font-semibold tabular-nums">{p.metric}</span>{/if}</div>
       <p class="label mt-1">{p.detail}</p>
      </div>
     {/each}
    </div>
   </section>
  {/if}
  {#if ai.statistics}
   {const st=$derived(ai.statistics)}
   <section class="rounded-lg border">
    <div class="flex flex-wrap items-center justify-between gap-2 border-b px-4 py-3">
     {@render head(CircleCheck,`Statistics database (${st.database})`,st.note||(st.evaluated?`${st.achievements} achieved · ${st.errors} errors across ${st.evaluated} evaluated predictions (${st.pending} awaiting maturity)`:`${st.totalPredictions} predictions saved; evaluating as target dates complete`))}
     <Button variant="outline" size="sm" onclick={()=>open('statistics')}>View statistics &amp; charts</Button>
    </div>
    <div class="grid gap-4 p-4 sm:grid-cols-2 xl:grid-cols-4">
     {@render tile('Stored predictions',String(st.totalPredictions),`${st.pending} upcoming · ${st.evaluated} checked`)}
     {@render tile('Achievements',String(st.achievements),st.evaluated?`${st.accuracyPct.toFixed(1)}% hit rate`:'Pending first evaluation')}
     {@render tile('Errors',String(st.errors),st.evaluated?`Avg error ${st.meanPctError.toFixed(1)}%`:'—')}
     {@render tile('Win streak',String(st.streak),'Consecutive achieved checks')}
    </div>
   </section>
  {/if}
  <Collapsible.Root class="rounded-lg border px-4 py-3"><Collapsible.Trigger class="w-full cursor-pointer text-left font-medium">How the models work</Collapsible.Trigger>
   <Collapsible.Content><ul class="label mt-2 grid list-disc gap-1.5 pl-5">
    <li><b>Sales forecast:</b> six models — damped Holt-Winters with a weekly pattern, the Theta method, a harmonic regression (trend, weekdays and yearly festival waves, ridge least squares), a seasonal naive, SARIMA (its order picked by AIC) and a Kalman filter (local linear trend, damped) — each weighed by how well it foretold the last four weeks held back. Ranges come from those held-back errors, widened when one day's error runs into the next. Festival and wedding months join once 13 months of bills exist.</li>
    <li><b>Demand:</b> each product is classed by how often and how evenly it sells (Syntetos-Boylan: smooth, erratic, now and then, lumpy) and smoothed by the method made for its class: exponential smoothing, Croston with the Syntetos-Boylan correction, or Teunter-Syntetos-Babai for demand that may be dying out. The chance of a sale is a negative binomial of weekly sale days; trends are Mann-Kendall tests with Sen's slope, and only a significant trend moves the forecast. Berlekamp–Massey finds products that sell on a regular weekly rhythm, and Black–Litterman blends the stock you hold with what sells into a target mix by group.</li>
    <li><b>Reordering:</b> lead times from your own purchase orders, safety stock for demand and lead time both varying, the supplier with the best margin, and the purity mix customers buy. Q-learning learns each top product's weekly stock rule in a simulator of its own sales, shown beside the plan to compare.</li>
    <li><b>Customers:</b> the BG/NBD model of who is still buying and how often, and the Gamma-Gamma model of how much, fitted by maximum likelihood to all your buyers; RFM scores in fifths name the segments. In amount or in fine. Gradient-boosted trees, trained on your own past weeks, give each customer's chance to buy in 30 days; Metropolis–Hastings gives how long credit bills take to be paid.</li>
    <li><b>Also from the analytics engine (Models tab):</b> the sales regime (hidden Markov model), the fine rate between readings (Gaussian process) and payments that exactly pay open invoices (subset sum) join the briefing once each has the data it needs.</li>
   </ul></Collapsible.Content>
  </Collapsible.Root>

  {@render meaning('overview')}
 {:else if tab==='forecast'&&ai&&forecast}
  <div class="flex flex-wrap items-center justify-between gap-3">
   <p class="label">{store.metal} {forecastKind==='profit'?'profit':'sales'} from issued sales and retail bills, less returns{activeMeasure==='amount'?(forecastKind==='profit'?', in rupee profit':', with tax'):activeMeasure==='fine'?', in fine':', in net weight'}. The range holds 8 in 10 likely outcomes.</p>
   <div class="flex flex-wrap gap-2">
    {@render toggle([['sales','Sales'],['profit','Profit']],forecastKind,v=>forecastKind=v as 'sales'|'profit','Forecast series')}
    {@render toggle(measures,activeMeasure,v=>measure=v as Measure,'Measure')}
   </div>
  </div>
  {#if !forecast.ready}<p class="rounded-lg border px-4 py-6 text-center">{forecastKind==='profit'?'Profit forecast starts once bills have products with rates/wastage (or General defaults in Statistics & Profit).':`The forecast starts after your first full day of ${store.metal.toLowerCase()} sales.`}</p>
  {:else}
   {#if forecast.early}<p class="rounded-lg border bg-muted px-4 py-3 text-sm">Early estimate from your first days of sales: your average day so far, held for the days ahead. The forecasting models, with weekdays and trend, take over after 14 days of sales.</p>{/if}
   <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
    {@render tile('Next 7 days',show(forecast.next7.value),showRange(forecast.next7))}
    {@render tile('Next 30 days',show(forecast.next30.value),forecast.change!==null?`${forecast.change>=0?'+':''}${Math.round(forecast.change*100)}% on the last 30 days`:showRange(forecast.next30))}
    {@render tile('Next 90 days',show(forecast.next90.value),showRange(forecast.next90))}
    {@render tile('Accuracy',forecast.accuracy!==null?pct(forecast.accuracy):'—',forecast.accuracy!==null?'On the last 4 weeks, held back':'Needs 12 weeks of sales')}
   </div>
   <section class="min-w-0 rounded-lg border">
    <div class="border-b px-4 py-3">{@render head(TrendingUp,forecastKind==='profit'?'Weekly profit and forecast':'Weekly sales and forecast','The last 26 weeks, and the next 13 with their likely range.')}</div>
    <div class="p-4">
     <div class="relative h-56 pl-14">
      {#each [1,0.5,0] as f (f)}<div class={['absolute right-0 left-14 border-t',f?'border-dashed':'border-foreground/40']} style:bottom={`${f*100}%`}><span class="label absolute top-0 -left-14 w-12 -translate-y-1/2 text-right tabular-nums">{axis(top*f)}</span></div>{/each}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="absolute inset-y-0 right-0 left-14" onmousemove={track} onmouseleave={()=>hover=-1}>
       <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" class="size-full overflow-visible" aria-hidden="true">
        {#if band}<polygon points={band} class="fill-neutral-200"/>{/if}
        {#if split>0}<line x1={x(split-0.5)} x2={x(split-0.5)} y1="0" y2={H} class="stroke-neutral-400" stroke-dasharray="3 3" vector-effect="non-scaling-stroke"/>{/if}
        <polyline points={actualPath} fill="none" class="stroke-black" stroke-width="2" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
        {#if forecastPath}<polyline points={forecastPath} fill="none" class="stroke-black" stroke-width="2" stroke-dasharray="6 4" vector-effect="non-scaling-stroke"/>{/if}
        {#if hover>=0&&weeks[hover]}<line x1={x(hover)} x2={x(hover)} y1="0" y2={H} class="stroke-neutral-500" vector-effect="non-scaling-stroke"/>{/if}
       </svg>
       {#if hover>=0&&weeks[hover]}{const w=$derived(weeks[hover])}
        <span class="pointer-events-none absolute size-2.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white bg-black" style:left={`${x(hover)/W*100}%`} style:top={`${y(w.actual??w.forecast??0)/H*100}%`}></span>
        <div class="pointer-events-none absolute top-0 z-10 grid min-w-44 gap-0.5 rounded-md border bg-white px-3 py-2 text-xs shadow-md" style:left={`${x(hover)/W*100}%`} style:transform={`translateX(${hover<4?'0':hover>weeks.length-5?'-100%':'-50%'})`}>
         <div class="font-medium">Week of {dateLabel(w.label)}</div>
         {#if w.actual!==undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">{forecastKind==='profit'?'Profit':'Sales'}</span><span class="tabular-nums">{show(w.actual)}</span></div>{/if}
         {#if w.forecast!==undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Forecast</span><span class="tabular-nums">{show(w.forecast)}</span></div><div class="flex justify-between gap-4"><span class="text-muted-foreground">Likely</span><span class="tabular-nums">{show(w.low!)} – {show(w.high!)}</span></div>{/if}
        </div>
       {/if}
      </div>
     </div>
     <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
      <span class="label inline-flex items-center gap-1.5"><span class="h-0.5 w-5 bg-black"></span>{forecastKind==='profit'?'Profit':'Sales'}</span>
      <span class="label inline-flex items-center gap-1.5"><span class="w-5 border-t-2 border-dashed border-black"></span>Forecast</span>
      <span class="label inline-flex items-center gap-1.5"><span class="h-3 w-5 rounded-sm bg-neutral-200"></span>Likely range</span>
      <Collapsible.Root class="ml-auto"><Collapsible.Trigger class="label cursor-pointer hover:text-black">Show as a table</Collapsible.Trigger>
       <Collapsible.Content><Table.Root class="data-table mt-2 w-full"><thead><tr><th>Week of</th><th class="num">{forecastKind==='profit'?'Profit':'Sales'}</th><th class="num">Forecast</th><th class="num">Likely range</th></tr></thead><tbody>{#each weeks as w (w.label)}<tr><td>{dateLabel(w.label)}</td><td class="num">{w.actual!==undefined?show(w.actual):'—'}</td><td class="num">{w.forecast!==undefined?show(w.forecast):'—'}</td><td class="num">{w.forecast!==undefined?`${show(w.low!)} – ${show(w.high!)}`:'—'}</td></tr>{/each}</tbody></Table.Root></Collapsible.Content>
      </Collapsible.Root>
     </div>
    </div>
   </section>
   <div class="grid gap-6 lg:grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)]">
    <section class="min-w-0 rounded-lg border">
     <div class="border-b px-4 py-3">{@render head(CalendarClock,'By month',forecast.festival?'Festival and wedding months are in the forecast.':'Festival months join the forecast once 13 months of bills exist.')}</div>
     <ol class="grid gap-2 p-4">{#each forecast.months as m (m.month)}<li class="grid grid-cols-[3.5rem_minmax(0,1fr)_auto] items-center gap-3 text-sm">
      <span class={['label',m.month===today().slice(0,7)&&'font-semibold text-foreground']}>{monthName(m.month)}</span>
      <span class="relative block h-3 overflow-hidden rounded-full bg-muted">{#if m.forecast!==undefined}<span class="absolute inset-y-0 left-0 rounded-full border border-dashed border-muted-foreground bg-[repeating-linear-gradient(135deg,var(--input)_0_2px,transparent_2px_6px)]" style:width={`${Math.max(0,m.forecast)/monthTop*100}%`}></span>{/if}{#if m.actual}<span class="absolute inset-y-0 left-0 rounded-full bg-black" style:width={`${Math.max(0,m.actual)/monthTop*100}%`}></span>{/if}</span>
      <span class="text-right tabular-nums">{m.forecast!==undefined?`${show(m.forecast)}`:show(m.actual??0)}{#if m.forecast!==undefined}<span class="label block">{m.actual?'so far + forecast':'forecast'}</span>{/if}</span>
     </li>{/each}</ol>
    </section>
    <div class="grid content-start gap-6">
     <section class="min-w-0 rounded-lg border">
      <div class="border-b px-4 py-3">{@render head(CalendarClock,'By day of the week',`Average ${forecastKind==='profit'?'profit':'sales'} a day, the last six months.`)}</div>
      <ol class="grid gap-2 p-4">{#each weekdays as d,i (d)}<li class="grid grid-cols-[6rem_minmax(0,1fr)_auto] items-center gap-3 text-sm"><span>{d}</span><span class="block h-2 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${Math.max(0,forecast.weekday[i])/dayTop*100}%`}></span></span><span class="tabular-nums">{show(forecast.weekday[i])}</span></li>{/each}</ol>
     </section>
     <section class="min-w-0 rounded-lg border">
      <div class="border-b px-4 py-3">{@render head(BrainCircuit,'The models','Each one\'s share of the forecast, by its error on the held-back weeks.')}</div>
      <ul class="grid gap-2 p-4">{#each forecast.models as m (m.name)}<li class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-3 text-sm"><span><span class="font-medium">{m.name}</span>{#if m.error}<span class="label block">Off by {show(m.error)} a day</span>{/if}</span><span class="tabular-nums">{pct(m.weight)}</span></li>{/each}</ul>
      <p class="label border-t px-4 py-2">Trend of weekly {forecastKind==='profit'?'profit':'sales'}: {forecast.trend.p<0.1?`${forecast.trend.slope>0?'rising':'falling'}, about ${show(Math.abs(forecast.trend.slope))} a week each week`:'no clear trend'} (Mann-Kendall, {pValue(forecast.trend.p)}).</p>
     </section>
    </div>
   </div>
   <p class="label">Model: {forecast.method}.</p>
  {/if}

  {@render meaning('forecast')}
 {:else if tab==='patterns'&&ai}
  <AiPatterns {ai}/>
  {@render meaning('patterns')}
 {:else if tab==='demand'&&ai}
  <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
   {@render tile('Likely to sell this week',String(selling.filter(d=>d.prob7>=0.5).length),'Products, 1 in 2 chance or better')}
   {@render tile('Expected next 30 days',grams(Math.round(selling.reduce((s,d)=>s+d.next30,0))),'Net weight, all products, trend included')}
   {@render tile('Rising',String(selling.filter(d=>d.trend==='rising'||d.trend==='new').length),'Significant upward trend, or new')}
   {@render tile('Falling',String(selling.filter(d=>d.trend==='falling').length),'Significant downward trend')}
  </div>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(TrendingUp,'What will sell, and when','Each product\'s chance of a sale and expected weight, from its own pattern over the last year.')}</div>
   <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Product</th><th class="num">This week</th><th class="num">This month</th><th>Next sale</th><th class="num">Next 30 days</th><th>Trend</th><th>Pattern</th><th class="num">Sold 30 / 90 days</th><th class="num pr-4">Stock lasts</th></tr></thead><tbody>
    {#each cap('selling',selling) as d (d.id)}<tr><td class="pl-4"><a href={`/products/${d.id}`} class="font-medium hover:underline">{d.name}</a><div class="label">{[d.code,d.group].filter(Boolean).join(' · ')}</div></td>
     <td class="num"><span class="inline-flex items-center gap-2"><span class="hidden h-1.5 w-12 overflow-hidden rounded-full bg-muted sm:block"><span class="block h-full bg-black" style:width={pct(d.prob7)}></span></span>{pct(d.prob7)}</span></td><td class="num">{pct(d.prob30)}</td><td>{nextSale(d)}<div class="label">{d.lastSold?`Last ${dateLabel(d.lastSold)}`:''}</div></td><td class="num">{grams(Math.round(d.next30))}</td><td>{@render trend(d.trend,d.trendP)}</td>
     <td><span class="text-sm">{demandClasses[d.class]}</span><div class="label" title={`ADI ${d.adi.toFixed(2)} · CV² ${d.cv2.toFixed(2)}`}>{d.method}</div>{#if d.rhythm?.regular}<div class="label" title={`Weeks sold (1) and not (0): ${d.rhythm.pattern}. Linear complexity ${d.rhythm.complexity} over ${d.rhythm.weeks} weeks; right ${d.rhythm.hits} of the last ${d.rhythm.tested} weekly calls.`}>Regular rhythm · {d.rhythm.next?'sale':'no sale'} next week</div>{/if}</td><td class="num">{grams(Math.round(d.sold30))}<div class="label">{grams(Math.round(d.sold90))}</div></td><td class={['num pr-4',d.cover!==null&&d.cover<15&&'font-semibold']}>{d.stock<=0?'Out of stock':lasts(d.cover)}</td></tr>
    {:else}<tr><td colspan="9">{@render empty('No product sold in the last year.')}</td></tr>{/each}
   </tbody></Table.Root></div>
   {@render more('selling',selling.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(PackageSearch,'By product group','Expected sales in the next 30 days against stock.')}</div>
   <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Group</th><th class="num">Products selling</th><th class="num">Next 30 days</th><th class="num">Stock</th><th class="num">Rising</th><th class="num pr-4">Target stock</th></tr></thead><tbody>
    {#each cap('groups',groups) as g (g.group)}<tr><td class="pl-4 font-medium">{g.group}</td><td class="num">{g.products}</td><td class="num">{grams(Math.round(g.next30))}</td><td class={['num',g.stock<g.next30&&'font-semibold text-destructive']}>{grams(g.stock)}</td><td class="num">{g.rising||'—'}</td><td class="num pr-4">{#if g.target!==undefined&&g.hold!==undefined}{pct(g.target)}<div class="label">now {pct(g.hold)}{g.move!==undefined&&Math.abs(g.move)>=1000?` · ${g.move>0?'add':'cut'} ${grams(Math.round(Math.abs(g.move)))}`:''}</div>{:else}—{/if}</td></tr>
    {:else}<tr><td colspan="6">{@render empty('No sales to group yet.')}</td></tr>{/each}
   </tbody></Table.Root></div>
   {@render more('groups',groups.length)}
  </section>

  {@render meaning('demand')}
 {:else if tab==='reorder'}
  <section class="rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(ShoppingCart,'How the reorder is worked out','Six steps, for each product that sells.')}</div>
   <ol class="label grid gap-1.5 px-4 py-3 sm:grid-cols-2">{#each steps as s,i (i)}<li class="flex gap-2"><span class="grid size-5 shrink-0 place-items-center rounded-full bg-black text-[11px] font-semibold text-white">{i+1}</span><span>{s}</span></li>{/each}</ol>
  </section>
  <div class="flex flex-wrap items-end gap-3 rounded-lg border p-4">
   <label class="field w-44"><span class="label">Lead time when none is known (days)</span><Input type="number" min="1" max="120" inputmode="numeric" bind:value={lead} onchange={makePlan}/></label>
   <label class="field w-40"><span class="label">Order enough for</span><NativeSelect class="w-full" bind:value={cover} onchange={makePlan}>{#each [15,30,45,60,90] as d (d)}<option value={d}>{d} days</option>{/each}</NativeSelect></label>
   <label class="field w-44"><span class="label">Never run out on</span><NativeSelect class="w-full" bind:value={service} onchange={makePlan}><option value={90}>9 days in 10</option><option value={95}>19 days in 20</option><option value={99}>99 days in 100</option></NativeSelect></label>
   <div class="ml-auto flex flex-wrap gap-2"><Button variant="outline" disabled={!toOrder.length} onclick={copyList}><Copy data-icon="inline-start"/>Copy list</Button><Button variant="outline" disabled={!plan?.items.length} onclick={reorderCSV}><FileDown data-icon="inline-start"/>CSV</Button>{#if writable}<Button disabled={!orders.length} onclick={()=>confirming=true}><Send data-icon="inline-start"/>Send {orders.length||''} purchase order{orders.length===1?'':'s'}</Button>{/if}</div>
  </div>
  {#if planError}<div class="grid justify-items-center gap-3 rounded-lg border px-4 py-8 text-center"><p class="label">{planError}</p><Button variant="outline" onclick={makePlan}>Try again</Button></div>
  {:else if !plan}<p class="label rounded-lg border px-4 py-10 text-center">Working out the reorder plan…</p>
  {:else}
   <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
    {@render tile('Order now',String(plan.items.filter(r=>r.urgency==='now').length),'Would run out before new stock arrives')}
    {@render tile('Order soon',String(plan.items.filter(r=>r.urgency==='soon').length),'At or below the reorder point')}
    {@render tile('Planned',String(planned.length),'Order within the next 30 days')}
    {@render tile('Lead time',leadWords(plan.lead),leadSource(plan.lead))}
   </div>
   {#if !plan.fineRatePaise}<p class="label">No fine rate yet (from a retail bill or a fine cut), so suppliers are ranked by touch + wastage, then labour.</p>{:else}<p class="label">Margins at today's fine rate of {money(plan.fineRatePaise)} a gram.</p>{/if}
   {#if sent.length}<section class="rounded-lg border px-4 py-3"><p class="font-medium">Purchase orders made</p><ul class="mt-1 grid gap-1">{#each sent as s (s.id)}<li class="flex flex-wrap items-center gap-2 text-sm"><a href={`/orders/${s.id}`} class="font-medium hover:underline">{s.code}</a><span class="label">{s.vendor} · {s.lines} line{s.lines===1?'':'s'}</span>{#if s.onAes}<span class="inline-flex items-center gap-1 rounded bg-muted px-1.5 py-0.5 text-xs font-medium"><Network class="size-3"/>Sent on AES to {s.aesName}</span>{/if}</li>{/each}</ul></section>{/if}
   <section class="min-w-0 rounded-lg border">
    <div class="border-b px-4 py-3">{@render head(Truck,'What to buy, from whom, and when','Tick the lines to send. Stock less open customer orders plus open purchase orders, against forecast demand while new stock is on its way.')}</div>
    <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr>{#if writable}<th class="pl-4"><span class="sr-only">Send</span></th>{/if}<th class={writable?'':'pl-4'}>Product</th><th>1 · Demand</th><th>2 · Lead time</th><th>3 · Supplier</th><th>4 · Purity</th><th>5 · Stock-out</th><th class="num pr-4">Order</th></tr></thead><tbody>
     {#each cap('plan',plan.items.filter(r=>r.urgency!=='ok'&&r.urgency!=='over')) as r (r.id)}{const v=$derived(vendorOf(r))}<tr>
      {#if writable}<td class="pl-4"><Checkbox aria-label={`Send ${r.name}`} disabled={!v||!orderQty(r)||(!plan.imitation&&!r.purity.length)} title={!v?'No supplier yet':!plan.imitation&&!r.purity.length?'No purity known yet: make this order by hand':undefined} checked={picked.includes(r.id)} onCheckedChange={checked=>picked=checked?[...picked,r.id]:picked.filter(x=>x!==r.id)}/></td>{/if}
      <td class={writable?'':'pl-4'}><a href={`/products/${r.id}`} class="font-medium hover:underline">{r.name}</a><div class="label">{[r.code,r.group].filter(Boolean).join(' · ')}</div><span class={['text-xs font-semibold',r.urgency==='now'&&'text-destructive']}>{urgencyWords[r.urgency]}</span></td>
      <td>{grams(Math.round(r.daily))} a day<div class="label">{demandClasses[r.class]}{r.trend?` · `:''}{@render trend(r.trend,r.trendP)}</div><div class="label">Sold {grams(Math.round(r.sold30))} in 30 days{r.committed?` · ${grams(r.committed)} ordered`:''}{r.waiting?` · ${grams(r.waiting)} web`:''}</div></td>
      <td>{leadWords(r.lead)}<div class="label">{leadSource(r.lead)}</div></td>
      <td>{#if (r.vendors??[]).length}{#if (r.vendors??[]).length>1}<NativeSelect size="sm" class="w-full text-sm" aria-label={`Supplier for ${r.name}`} value={v?.id} onchange={e=>chosenVendor[r.id]=e.currentTarget.value}>{#each r.vendors??[] as o (o.id)}<option value={o.id}>{o.name}</option>{/each}</NativeSelect>{:else}<span class="font-medium">{v?.name}</span>{/if}
       {#if v}<div class="label">{v.margin!==null?`Margin ${money(Math.round(v.margin))}/g`:`Touch + wastage ${percent(Math.round(v.finePct))}`}{v.source==='group'?' · same group':v.source==='orders'?' · from your orders':''}</div>{#if v.orders}<div class="label">Ordered {v.orders}× · last {dateLabel(v.lastOrder)}, {grams(v.lastQty)}{v.usualQty?` · usually ${grams(v.usualQty)}`:''}</div>{/if}{#if v.onAes}<span class="inline-flex items-center gap-1 rounded bg-muted px-1.5 py-0.5 text-xs font-medium"><Network class="size-3"/>On AnnexOne: sent on AES</span>{/if}{/if}
       {:else}<span class="label">No purchase yet</span><div><a class="label underline" href="/orders/new?type=purchase">Make a purchase order</a></div>{/if}</td>
      <td>{#each r.purity as p (p.touchBps)}<div class="text-sm tabular-nums">{percent(p.touchBps)} <span class="label">{pct(p.share)}</span></div>{:else}<span class="label">—</span>{/each}</td>
      <td>{r.stockoutIn===null?'Not soon':`In ${lasts(r.stockoutIn).toLowerCase()}`}<div class="label">{r.orderIn===null?'':r.orderIn===0?'Order today':`Order by ${dateLabel(r.orderBy)}`}</div><div class="label">Position {grams(r.position)}{r.onOrder?` (${grams(r.onOrder)} on order)`:''}</div></td>
      <td class="num pr-4 font-semibold">{orderQty(r)?grams(orderQty(r)):'—'}{#if !r.qty&&r.planQty}<div class="label font-normal">when due</div>{/if}{#if r.qtyBasis==='usual'}<div class="label font-normal">your usual order</div>{/if}<div class="label font-normal">Reorder at {grams(Math.round(r.point))}</div>{#if r.learned}<div class="label font-normal" title={`Learned by Q-learning on this product's weekly sales; the base-stock rule's level is ${grams(r.learned.baseUpTo)}`}>Learned: up to {grams(r.learned.upTo)} at {grams(r.learned.at)}</div>{/if}</td></tr>
     {:else}<tr><td colspan={writable?8:7}>{@render empty('Nothing to buy: stock covers the coming weeks at the forecast pace.')}</td></tr>{/each}
    </tbody></Table.Root></div>
    {@render more('plan',plan.items.filter(r=>r.urgency!=='ok'&&r.urgency!=='over').length)}
   </section>
   {#if over.length}<section class="min-w-0 rounded-lg border">
    <div class="border-b px-4 py-3">{@render head(PackageSearch,'Overstocked','More than six months of stock at the present pace: money held in metal. Show these first, or hold back on buying.')}</div>
    <ul>{#each cap('over',over) as r (r.id)}<li class="border-b last:border-0"><a href={`/products/${r.id}`} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.name}</span><span class="label">{grams(r.stock)} in stock</span></span><span class="num text-xs">{lasts(r.cover)}</span></a></li>{/each}</ul>
    {@render more('over',over.length)}
   </section>{/if}
  {/if}

  {@render meaning('reorder')}
 {:else if tab==='models'}
  <section class="grid gap-4">
   <div class="flex flex-wrap items-start justify-between gap-3">
    <div class="max-w-3xl">{@render head(FlaskConical,'Analytics engine','Every model on your list, matched to the books it fits. A model runs once your books hold what it needs, waits until then (showing how far along they are), and a few never apply. Worked out on your server and kept until your books change; then worked out again by itself.')}</div>
    <Button variant="outline" size="sm" disabled={modelsBusy} onclick={()=>loadEngine(true)}><RefreshCw data-icon="inline-start" class={modelsBusy?'animate-spin':''}/>{modelsBusy?'Working…':'Work out now'}</Button>
   </div>
   {#if modelsError&&!models}<div class="grid justify-items-center gap-3 rounded-lg border px-4 py-10 text-center"><p class="font-medium">The models could not be worked out</p><p class="label">{modelsError}</p><Button variant="outline" onclick={()=>loadEngine()}>Try again</Button></div>
   {:else if !models}<p class="label rounded-lg border px-4 py-10 text-center">Working out every model on your books…</p>
   {:else}
    <div class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">{#each profileTiles as [label,value] (label)}{@render tile(label,value,'')}{/each}</div>
    <p class="label">{models.counts.active} running · {models.counts.waiting} waiting for data · {models.counts.never} never apply{models.counts.failed?` · ${models.counts.failed} failed`:''} — {computedWords(models)}</p>
    <div class="grid gap-3 lg:grid-cols-2">
     {#each running as m (m.id)}
      <article class="min-w-0 rounded-lg border">
       <div class="flex items-start gap-2.5 border-b px-4 py-3">{#if m.status==='failed'}<Ban class="mt-0.5 size-4 shrink-0 text-destructive"/>{:else}<CircleCheck class="mt-0.5 size-4 shrink-0"/>{/if}<div class="min-w-0"><h3 class="font-semibold">{m.name}</h3><p class="label">{covers(m)}</p></div><span class="label ml-auto shrink-0 tabular-nums">{m.ms} ms</span></div>
       <div class="grid gap-3 px-4 py-3">
        <p class={m.status==='failed'?'text-destructive':''}>{m.status==='failed'?`Could not run: ${m.summary}`:m.summary}</p>
        {#if m.facts?.length}<dl class="grid gap-x-4 gap-y-1 text-sm sm:grid-cols-2">{#each m.facts as f,i (i)}<div class="flex min-w-0 justify-between gap-3 border-b py-1 sm:block sm:border-0"><dt class="label">{f.label}</dt><dd class="font-medium tabular-nums sm:truncate" title={f.value}>{f.value}</dd></div>{/each}</dl>{/if}
        <p class="label"><span class="font-medium text-foreground">Reads</span> {m.reads}. <span class="font-medium text-foreground">Answers</span> {m.answers}</p>
        {#if m.result!==undefined}<Collapsible.Root><Collapsible.Trigger class="label cursor-pointer hover:text-black">Show the numbers</Collapsible.Trigger><Collapsible.Content><pre class="mt-2 max-h-72 overflow-auto rounded-md bg-muted p-3 text-xs">{JSON.stringify(m.result,null,1)}</pre></Collapsible.Content></Collapsible.Root>{/if}
       </div>
      </article>
     {:else}<p class="label rounded-lg border px-4 py-6 text-center lg:col-span-2">No model has enough of your books yet. The list below shows what each one is waiting for.</p>{/each}
    </div>
    {#if waitingModels.length}
     <section class="min-w-0 rounded-lg border">
      <div class="border-b px-4 py-3">{@render head(Hourglass,'Waiting for data','Each switches on by itself the first time your books reach what it needs.')}</div>
      <ul>{#each waitingModels as m (m.id)}<li class="grid gap-1.5 border-b px-4 py-3 last:border-0 sm:grid-cols-[minmax(0,16rem)_minmax(0,1fr)_8rem] sm:items-center sm:gap-4">
       <span class="min-w-0"><span class="block font-medium">{m.name}</span><span class="label block truncate" title={m.answers}>{m.answers}</span></span>
       <span class="label min-w-0">{(m.need??[]).join(' · ')}</span>
       <span class="flex items-center gap-2"><span class="block h-2 flex-1 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${Math.round(m.progress*100)}%`}></span></span><span class="label w-9 text-right tabular-nums">{Math.round(m.progress*100)}%</span></span>
      </li>{/each}</ul>
     </section>
    {/if}
    {#if neverModels.length}
     <section class="min-w-0 rounded-lg border">
      <div class="border-b px-4 py-3">{@render head(Ban,'Never apply to these books','Methods from the list that need a structure business books do not have.')}</div>
      <ul>{#each neverModels as m (m.id)}<li class="border-b px-4 py-3 last:border-0"><span class="font-medium">{m.name}</span><p class="label mt-0.5">{m.summary}</p></li>{/each}</ul>
     </section>
    {/if}
   {/if}
  </section>
  {@render meaning('models')}
 {:else if tab==='customers'&&ai&&people}
  <div class="flex flex-wrap items-center justify-between gap-3">
   <p class="label">{people.model}. {activeSide==='fine'?'Spend in the fine they bought.':'Spend in rupees, with tax.'}</p>
   {#if !ai.imitation}{@render toggle([['amount','Amount'],['fine','Fine']],activeSide,v=>{side=v as 'amount'|'fine';segment=''},'Customers in')}{/if}
  </div>
  <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
   {@render tile('Buyers',people.total.toLocaleString('en-IN'),'Customers and retail buyers by phone')}
   {@render tile('Come back',pct(people.repeatRate),'Bought on two days or more')}
   {@render tile('Usual gap',people.medianGap!==null?`${Math.round(people.medianGap)} days`:'—','Between visits, for those who return')}
   {@render tile('Next 12 months',value(people.totalValue12?.[activeSide]??people.list.reduce((s,c)=>s+c[activeSide].value12,0)),'Expected from these buyers')}
   {#if people.pay}{@render tile('Paid in',`${Math.round(people.pay.median)} days`,`Credit bills, the middle one · ${pct(people.pay.within30)} within 30 days`)}{/if}
   {#if people.pay&&people.pay.openDue>0}{@render tile('Coming in, 30 days',money(people.pay.collect30),`Of ${money(people.pay.openDue)} owed on ${people.pay.open} open bill${people.pay.open===1?'':'s'}`)}{/if}
   {#if people.buyAuc!==undefined}{@render tile('Buy prediction',`AUC ${people.buyAuc.toFixed(2)}`,'Ranking quality on weeks it did not learn from')}{/if}
  </div>
  {#if due.length}<section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Repeat,'Due to buy again','From each customer\'s usual gap between visits: overdue first, then the next two weeks.')}</div>
   <ul>{#each cap('due',due) as c (c.key)}<li class="flex flex-wrap items-center gap-3 border-b px-4 py-2.5 last:border-0">
    <span class="min-w-0 flex-1">{#if c.id}<a href={`/customers/${c.id}`} class="block truncate font-medium hover:underline">{c.name}</a>{:else}<span class="block truncate font-medium">{c.name}</span>{/if}<span class="label block truncate">Every {Math.round(c.gap??0)} days · last {dateLabel(c.last)} · {pct(c.alive)} still buying{c.groups.length?` · ${c.groups.join(', ')}`:''}</span></span>
    <span class={['text-sm',c.due==='overdue'&&'font-semibold']}>{c.due==='overdue'?'Overdue':`Around ${dateLabel(c.nextDate)}`}</span>
    {#if c.phone}<span class="flex gap-1"><Button variant="ghost" size="icon" href={tel(c.phone)} aria-label={`Phone ${c.name}`} title="Phone"><Phone/></Button><Button variant="ghost" size="icon" href={wa(c.phone)} target="_blank" rel="noopener noreferrer" aria-label={`WhatsApp ${c.name}`} title="WhatsApp"><MessageCircle/></Button></span>{/if}
   </li>{/each}</ul>
   {@render more('due',due.length)}
  </section>{/if}
  <section class="min-w-0 rounded-lg border">
   <div class="flex flex-wrap items-start justify-between gap-3 border-b px-4 py-3">{@render head(Users,'Customer segments',`By how lately, how often and how much (${activeSide==='fine'?'fine':'amount'}) each bought in the last 12 months, scored in fifths.`)}<Input class="w-full sm:w-56" placeholder="Search name or phone" aria-label="Search customers" bind:value={who}/></div>
   <div class="no-scrollbar flex gap-1.5 overflow-x-auto border-b px-4 py-2.5">
    <Button size="sm" variant={!segment?'default':'outline'} class="shrink-0 rounded-full" aria-pressed={!segment} onclick={()=>segment=''}>All {people.total}</Button>
    {#each Object.entries(segments) as [s,info] (s)}{#if people.count[activeSide][s as Segment]}<Button size="sm" variant={segment===s?'default':'outline'} class="shrink-0 rounded-full" aria-pressed={segment===s} title={info.about} onclick={()=>segment=s as Segment}>{info.label} {people.count[activeSide][s as Segment]}</Button>{/if}{/each}
   </div>
   {#if segment}<p class="label border-b px-4 py-2">{segments[segment].about}. <b class="text-foreground">Next step:</b> {segments[segment].act}.</p>{/if}
   <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Customer</th><th>Segment</th><th>Last bought</th><th class="num">Visits</th><th class="num">{activeSide==='fine'?'Fine bought':'Spent'}</th><th class="num">Average visit</th><th class="num">Still buying</th><th class="num">Buys in 30 days</th><th class="num">Next 12 months</th><th class="pr-4">Likes</th></tr></thead><tbody>
    {#each cap('customers',customers) as c (c.key)}<tr><td class="pl-4">{#if c.id}<a href={`/customers/${c.id}`} class="font-medium hover:underline">{c.name}</a>{:else}<span class="font-medium">{c.name}</span>{/if}<div class="label">{c.phone}{c.id?'':c.phone?' · retail':'Retail'}</div></td>
     <td><span class="text-sm font-medium">{segments[c[activeSide].segment].label}</span><div class="label">R{c.r} F{c.f} M{c[activeSide].m}</div></td><td>{ago(c.recency)}<div class="label">{c.weekday?`Often on ${c.weekday}s`:''}</div></td><td class="num">{c.visits}</td><td class="num">{value(c[activeSide].spend)}</td><td class="num">{value(c[activeSide].avgBill)}</td>
     <td class={['num',c.alive<0.4&&'font-semibold']}>{pct(c.alive)}</td><td class="num">{c.buy30!==undefined?pct(c.buy30):'—'}</td><td class="num">{value(c[activeSide].value12)}<div class="label">{c.expected12.toFixed(1)} visits</div></td><td class="pr-4">{c.groups.join(', ')||'—'}</td></tr>
    {:else}<tr><td colspan="10">{@render empty('No customer matches.')}</td></tr>{/each}
   </tbody></Table.Root></div>
   {@render more('customers',customers.length)}
   {#if people.total>people.list.length}<p class="label border-t px-4 py-2">The {people.list.length.toLocaleString('en-IN')} buyers worth most in the next 12 months are listed; the counts cover all {people.total.toLocaleString('en-IN')}.</p>{/if}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Sparkles,'Bought together','Product groups on the same bill more often than chance: suggest the second to whoever buys the first.')}</div>
   <ul>{#each people.pairs as p (p.a+p.b)}<li class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0"><span class="min-w-0"><span class="font-medium">{p.a}</span> <span class="label">with</span> <span class="font-medium">{p.b}</span></span><span class="label text-right tabular-nums">{p.bills} bills · {p.lift.toFixed(1)}× chance · {pct(p.confidence)} of the time</span></li>
   {:else}<li>{@render empty(people.baskets<20?'Needs more bills with several product groups.':'No two groups sell together more than chance.')}</li>{/each}</ul>
  </section>
  {@render meaning('customers')}
 {:else if tab==='deepdive'}
  <DeepDive {store}/>
  {@render meaning('deepdive')}
 {:else if tab==='statistics'}
  <AiStatisticsPanel {store} {ai} allModels={full} onRefresh={load}/>
  {@render meaning('statistics')}
 {/if}
</div>

<Dialog.Root bind:open={confirming}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>Send {orders.length} purchase order{orders.length===1?'':'s'}?</Dialog.Title><Dialog.Description>One order for each supplier, at their last terms on each product. A supplier on AnnexOne gets theirs on its AES page; tell the others yourself.</Dialog.Description></Dialog.Header>
 <ul class="grid gap-3">{#each orders as o (o.vendorId)}<li class="rounded-md border p-3"><div class="flex flex-wrap items-center justify-between gap-2"><span class="font-medium">{o.vendor}</span>{#if o.onAes}<span class="inline-flex items-center gap-1 rounded bg-muted px-1.5 py-0.5 text-xs font-medium"><Network class="size-3"/>AES · {o.aesName}</span>{:else}<span class="label">Not on AnnexOne</span>{/if}</div>
  <ul class="label mt-1 grid gap-0.5">{#each o.lines as l,i (i)}<li class="flex justify-between gap-3"><span class="truncate">{l.name}{l.touchBps?` · ${percent(l.touchBps)}`:''}</span><span class="tabular-nums">{grams(l.weightMg)}</span></li>{/each}</ul></li>{/each}</ul>
 <Dialog.Footer><Button variant="ghost" onclick={()=>confirming=false}>Cancel</Button><Button disabled={sending||!orders.length} onclick={send}><Send data-icon="inline-start"/>{sending?'Sending…':'Send'}</Button></Dialog.Footer>
</Dialog.Content></Dialog.Root>
