<script lang="ts">
 import { onMount, untrack } from 'svelte';
 import * as Table from '$lib/components/ui/table';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { BrainCircuit, CalendarClock, CalendarOff, Coins, Gauge, Layers, LineChart as ChartIcon, RefreshCw, Sparkles, Telescope, TrendingDown, TrendingUp, Users } from '@lucide/svelte';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import SeriesChart from './SeriesChart.svelte';
 import { api } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { dateLabel, fullAi, grams, money, percent, today } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // AnnexOne AI, built again on one live book (stats/src/board.rs): every tab reads the same figures, so a forecast or a
 // profit is the same wherever it shows. The server keeps the book in RAM and builds it again when any bill changes
 // (the company's list version), so the page is live whenever it loads. In gold and silver the main figure is fine;
 // money is shown beside it. Demand, patterns and reordering are the older models, under their own tab. Layers (what is
 // gathered, how it hangs together, what comes next) and Deep Dive are pages of their own, with their own reading.
 let {store}:{store:WorkspaceStore}=$props();
 type Tot={count:number;amountPaise:number;fineMg:number;weightMg:number};
 type Acc={key:string;name:string;extra:string;bills:number;lines:number;weightMg:number;saleFineMg:number;costFineMg:number;profitFineMg:number;retailProfitPaise:number;retailProfitFineMg:number;retailMetalPaise:number;retailRatePaise:number;labourPaise:number;amountPaise:number;totalFineMg:number;minTouchBps?:number;maxTouchBps?:number;id?:string;ranges?:Acc[]};
 type Day={day:string;salesFineMg:number;salesAmountPaise:number;returnsFineMg:number;returnsAmountPaise:number;retailAmountPaise:number;retailSoldFineMg:number;purchaseFineMg:number;purchaseAmountPaise:number;profitFineMg:number;retailProfitPaise:number;retailProfitFineMg:number;labourPaise:number;weightMg:number};
 type Errors={mae:number;rmse:number;wapePct:number;accuracyPct:number;bias:number;days:number};
 type Forecast={ready:boolean;method?:string;daysOfHistory:number;needDays?:number;history?:{day:string;actual:number}[];backtest?:{day:string;actual:number;predicted:number;error:number}[];weeks?:{from:string;to:string;actual:number;predicted:number;error:number}[];future?:{day:string;value:number;low:number;high:number}[];next7?:number;next30?:number;errors?:Errors};
 type Move={last:number;change1Pct:number|null;change7Pct:number|null;change30Pct:number|null;trend:string}|null;
 type Effect={days:number;corr?:number;slopePct?:number;strong?:boolean};
 type Predictions={measure:'fine'|'amount';sales:Forecast;profit:Forecast;price:{metal:string;source:string;points:{day:string;close:number}[];move:Move;effect:Effect;nudged:boolean};factors:{key:string;name:string;effect:Effect;move:Move;days:number}[]};
 type Board={metal:string;imitation:boolean;from:string;to:string;today:string;generatedAt:string;fullAi:boolean;measure:'fine'|'amount';
  totals:{sales:Tot;salesReturns:Tot;retail:Tot;purchases:Tot;netSalesFineMg:number;netSalesAmountPaise:number};
  profit:{invoice:{saleFineMg:number;costFineMg:number;profitFineMg:number;labourPaise:number;weightMg:number};retail:{profitPaise:number;profitFineMg:number;metalPaise:number;ratePaise:number};totalFineMg:number;totalPaise:number};
  invoices:Side;retailBills:Side;daily:Day[];predictions?:Predictions};
 // Invoices and retail bills are different bills with different buyers: each has its own ranges, products and customers (v1.72).
 type Side={ranges:Acc[];customers:Acc[];products:Acc[]};
 // A point is its moment, its price, and whether the market was open (1) or not (0).
 type Rates={latest:Record<string,{at:number;spot?:Record<string,{ltp?:number;high?:number;low?:number}>}>;series:Record<string,[number,number,number][]>;names:Record<string,string>;days:number;
  market:{mcx:boolean;world:boolean;turns:number;holiday:string;days:{ex:string;day:string;name:string;closed:boolean;from:number;to:number}[]}};

 let full=$derived(fullAi(store.user));
 const allTabs=[['overview','Overview',Sparkles],['layers','Layers',Layers],['profit','Profit & ranges',Coins],['customers','Customers',Users],['predictions','Predictions',CalendarClock],['market','Market rates',ChartIcon],['deepdive','Deep Dive',Telescope],['models','Demand & reorder',BrainCircuit]] as const;
 type Tab=(typeof allTabs)[number][0];
 // Predictions read every model, so they are for root and the people root lets in, as the Predictions page was.
 let tabs=$derived(allTabs.filter(t=>full||t[0]!=='predictions'));
 // Old links (the Predictions page, the old tabs) land on the tab that now has their figures.
 const moved:Record<string,Tab>={forecast:'predictions',statistics:'profit',demand:'models',patterns:'models',reorder:'models'};
 let tab=$derived.by<Tab>(()=>{const q=route.query.get('tab')??'';const t=(moved[q]??q) as Tab;return tabs.some(x=>x[0]===t)?t:'overview'});
 const open=(t:string)=>go(`/ai${t==='overview'?'':`?tab=${t}`}`,true);
 // These tabs read their own figures over their own time: the period and the board are not theirs.
 let own=$derived(['layers','market','deepdive','models'].includes(tab));

 // The period: this financial year (from 1 April) by default, a preset, or any two dates.
 const fyStart=(d:string)=>{const [y,m]=d.split('-').map(Number);return `${m>=4?y:y-1}-04-01`};
 // Days are counted at noon UTC: local midnight written as UTC is the day before in India, so 30 days came out as 31.
 const shift=(d:string,by:number)=>new Date(Date.parse(`${d}T12:00:00Z`)+by*86_400_000).toISOString().slice(0,10);
 const back=(days:number)=>shift(today(),1-days);
 let preset=$state('fy');let from=$state(fyStart(today()));let to=$state(today());
 function pick(p:string){preset=p;to=today();if(p==='fy')from=fyStart(to);else if(p==='month')from=`${to.slice(0,8)}01`;else if(p!=='custom')from=back(Number(p));if(p!=='custom')void load()}

 let board=$state<Board|null>(null);let loading=$state(false);let failed=$state('');
 async function load(){loading=true;failed='';try{board=(await api<{data:Board}>(`/ai/board?metal=${encodeURIComponent(store.metal)}&from=${from}&to=${to}`)).data}catch(e){failed=(e as Error).message}finally{loading=false}}
 onMount(()=>{void load()});
 // Live: another tab, device or person saved a bill, a payment or a record; the server's book is already new, so the
 // page loads again a moment later (once for a burst of changes).
 let seen=untrack(()=>JSON.stringify(store.changes));let timer:ReturnType<typeof setTimeout>|undefined;
 $effect(()=>{const now=JSON.stringify(store.changes);if(now===seen)return;seen=now;clearTimeout(timer);timer=setTimeout(()=>void load(),1500)});

 let imit=$derived(board?.imitation??false);
 // Fine in gold and silver, money in an imitation metal: the figure the business keeps its books in.
 const fine=(mg:number)=>`${grams(Math.round(mg))} fine`;
 const main=(mg:number,paise:number)=>imit?money(paise):fine(mg);
 const signed=(v:number,f:(v:number)=>string)=>`${v>0?'+':v<0?'−':''}${f(Math.abs(v))}`;
 const pct=(v:number|null|undefined,dp=1)=>v===null||v===undefined||!Number.isFinite(v)?'—':`${v>0?'+':''}${v.toFixed(dp)}%`;
 const rupees=(v:number)=>`₹${Math.round(v).toLocaleString('en-IN')}`;
 const short=(d:string)=>dateLabel(d).replace(/ \d{4}$/,'');
 // A range group's touch span, as Settings → Range groups writes it.
 const span=(a:Acc)=>a.minTouchBps||a.maxTouchBps?`${percent(a.minTouchBps??0)} – ${percent(a.maxTouchBps??0)}`:'';

 // Overview: sales against purchases, day by day, in the main measure. Sales are before returns; what came back has a line
 // of its own on the day it came, so a day's sales are never shown short. The charts hold every day from the first bill to
 // the last (the server sends only the days with bills), so a closed day shows as nothing and a gap keeps its width.
 let days=$derived(board?.daily??[]);
 let chartDays=$derived.by(()=>{const out:{day:string;d?:Day}[]=[];if(!days.length)return out;const by=new Map(days.map(d=>[d.day,d]));const last=days[days.length-1].day;
  for(let day=days[0].day;day<=last;day=shift(day,1))out.push({day,d:by.get(day)});return out});
 const daily=(of:(d:Day)=>number)=>chartDays.map(x=>x.d?of(x.d):0);
 let salesSeries=$derived(daily(d=>imit?d.salesAmountPaise+d.retailAmountPaise:d.salesFineMg+d.retailSoldFineMg));
 let returnSeries=$derived(daily(d=>imit?d.returnsAmountPaise:d.returnsFineMg));
 let buySeries=$derived(daily(d=>imit?d.purchaseAmountPaise:d.purchaseFineMg));
 let profitSeries=$derived(daily(d=>imit?d.labourPaise+d.retailProfitPaise:d.profitFineMg+d.retailProfitFineMg));
 const fmtMain=(v:number)=>imit?money(Math.round(v)):grams(Math.round(v));

 // Profit and Customers tabs: invoices or retail bills, never the two mixed.
 let kind=$state<'invoices'|'retail'>('invoices');
 let side=$derived(kind==='retail'?board?.retailBills:board?.invoices);
 // Profit tab: ranges, products or days, biggest profit first.
 let by=$state<'ranges'|'products'|'days'>('ranges');
 // Customers tab: search, and one customer's range breakdown open at a time.
 let who=$state('');let opened=$state('');
 let people=$derived((side?.customers??[]).filter(c=>!who.trim()||`${c.name} ${c.extra}`.toLowerCase().includes(who.trim().toLowerCase())));

 // Predictions: sales or profit, in the main measure.
 let series=$state<'sales'|'profit'>('sales');
 let pred=$derived(board?.predictions);
 let fc=$derived(pred?.[series]);
 let fcPoints=$derived.by(()=>{if(!fc?.ready)return null;const h=(fc.history??[]).slice(-60);const f=fc.future??[];const xs=[...h.map(x=>x.day),...f.map(x=>x.day)];
  const bt=new Map((fc.backtest??[]).map(b=>[b.day,b.predicted]));
  return {xs,actual:[...h.map(x=>x.actual),...f.map(()=>null)],tested:[...h.map(x=>bt.get(x.day)??null),...f.map(()=>null)],ahead:[...h.map((_,i)=>i===h.length-1?h[i].actual:null),...f.map(x=>x.value)],low:[...h.map(()=>null),...f.map(x=>x.low)],high:[...h.map(()=>null),...f.map(x=>x.high)]}});
 let bt=$derived(fc?.ready?(fc.backtest??[]):[]);

 // Market: the rates kept every minute, a day to a month of the one looked at; the metal's own MCX price first.
 let rates=$state.raw<Rates|null>(null);let rateDays=$state('1');let rateKey=$state(untrack(()=>/silver/i.test(store.metal)?'mcxsilver':'mcxgold'));let ratesFailed=$state('');let ratesAsked=0;
 // The answer asked for last is the one shown.
 async function loadRates(){const n=++ratesAsked;ratesFailed='';try{const d=(await api<{data:Rates}>(`/ai/rates?days=${rateDays}&sym=${rateKey}`)).data;if(n===ratesAsked)rates=d}catch(e){if(n===ratesAsked)ratesFailed=(e as Error).message}}
 $effect(()=>{if(tab==='market'){rateDays;rateKey;untrack(()=>void loadRates())}});
 // Every minute while the tab is open and looked at, as the server reads them.
 $effect(()=>{if(tab!=='market')return;const t=setInterval(()=>{if(!document.hidden)void loadRates()},60_000);return ()=>clearInterval(t)});
 let ratePts=$derived(rates?.series[rateKey]);
 // The minutes its market was shut are kept too, but the price only stood still then: they are drawn apart, in grey, each
 // run of them joined to the open minutes beside it.
 let ratesOpen=$derived((ratePts??[]).map(p=>p[2]?p[1]:null));
 let ratesShut=$derived((ratePts??[]).map((p,i,a)=>!p[2]||a[i-1]?.[2]===0||a[i+1]?.[2]===0?p[1]:null));
 const minute=(m:number)=>`${String(Math.floor(m/60)).padStart(2,'0')}:${String(m%60).padStart(2,'0')}`;
 const cities:Record<string,string>={COMEX:'COMEX (New York)',LONDON:'London',SHANGHAI:'Shanghai'};
 const when=(ms:number)=>new Date(ms).toLocaleString('en-IN',{day:'numeric',month:'short',hour:'2-digit',minute:'2-digit'});
 // The latest price of each symbol, from the first source that has it.
 const latestOf=(k:string)=>{if(!rates)return undefined;const sym=k==='mcxgold'?'gold':k==='mcxsilver'?'silver':k;const srcs=k.startsWith('mcx')?['moneycontrol']:['adinath','pritam'];
  for(const s of srcs){const v=rates.latest[s]?.spot?.[sym]?.ltp;if(typeof v==='number')return {v,src:s,at:rates.latest[s].at}}return undefined};

 const AiModels=import('./AiInsights.svelte');
 const StatLayers=()=>import('./StatLayers.svelte');
 const DeepDive=()=>import('./DeepDive.svelte');
</script>

{#snippet tile(label:string,value:string,note='',tone='')}<div class="min-w-0 rounded-lg border p-4"><div class="label">{label}</div><div class={['mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]',tone]}>{value}</div>{#if note}<p class="label mt-1 text-xs">{note}</p>{/if}</div>{/snippet}
{#snippet head(Icon:typeof Sparkles,title:string,about:string)}<div class="grid gap-0.5"><h3 class="flex items-center gap-2 font-semibold"><Icon class="size-4"/>{title}</h3><p class="label text-sm">{about}</p></div>{/snippet}
{#snippet sidePick()}<ToggleGroup.Root type="single" value={kind} onValueChange={v=>{if(v){kind=v as typeof kind;opened=''}}} variant="outline" class="justify-start" aria-label="Which bills"><ToggleGroup.Item value="invoices">Invoices · {board?.totals.sales.count??0}</ToggleGroup.Item><ToggleGroup.Item value="retail">Retail bills · {board?.totals.retail.count??0}</ToggleGroup.Item></ToggleGroup.Root>{/snippet}
<!-- One side's rows: invoices in fine (money in an imitation metal), retail bills in money with their metal and rate parts.
 Customers open to their range groups. -->
{#snippet accRow(a:Acc,sub:boolean)}
 {#if kind==='retail'}<td class="num tabular-nums">{money(a.amountPaise)}</td><td class="num tabular-nums">{money(a.retailMetalPaise)}</td><td class="num tabular-nums">{money(a.retailRatePaise)}</td><td class={['num tabular-nums',!sub&&'font-semibold',a.retailProfitPaise<0&&'text-red-700']}>{money(a.retailProfitPaise)}</td>{#if !imit}<td class="num tabular-nums">{grams(a.retailProfitFineMg)}</td>{/if}
 {:else if imit}<td class="num tabular-nums">{money(a.amountPaise)}</td><td class={['num tabular-nums',!sub&&'font-semibold',a.labourPaise<0&&'text-red-700']}>{money(a.labourPaise)}</td>
 {:else}<td class="num tabular-nums">{grams(a.saleFineMg)}</td><td class="num tabular-nums">{grams(a.costFineMg)}</td><td class={['num tabular-nums',!sub&&'font-semibold',a.profitFineMg<0&&'text-red-700']}>{grams(a.profitFineMg)}</td><td class="num tabular-nums">{money(a.labourPaise)}</td>{/if}
{/snippet}
{#snippet accTable(rows:Acc[],first:string,people:boolean)}
 {const cols=$derived(kind==='retail'?(imit?7:8):imit?5:7)}
 <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>{first}</th><th class="num">Bills</th><th class="num">Weight</th>
  {#if kind==='retail'}<th class="num">Sales</th><th class="num" title="(Retail touch + wastage) − (stock touch + purchase wastage), at the bill's fine rate">Metal profit</th><th class="num" title="What the line charged besides its metal, less the purchase rate">Rate profit</th><th class="num">Retail profit</th>{#if !imit}<th class="num">≈ Fine</th>{/if}
  {:else if imit}<th class="num">Sales</th><th class="num">Profit</th>
  {:else}<th class="num">Sold fine</th><th class="num">Cost fine</th><th class="num">Fine profit</th><th class="num">Labour</th>{/if}{#if people}<th></th>{/if}</tr></thead><tbody>
  {#each rows as a (a.key)}
   <tr><td>{#if people&&a.id}<a class="font-medium hover:underline" href={`/customers/${a.id}`}>{a.name}</a>{:else}<span class="font-medium">{a.name||'No range group'}</span>{/if}{#if span(a)||a.extra}<span class="label ml-1 text-xs">{span(a)||a.extra}</span>{/if}</td><td class="num">{a.bills}</td><td class="num tabular-nums">{grams(a.weightMg)}</td>{@render accRow(a,false)}{#if people}<td>{#if a.ranges?.length}<Button variant="ghost" size="sm" onclick={()=>opened=opened===a.key?'':a.key}>{opened===a.key?'Hide':'Ranges'}</Button>{/if}</td>{/if}</tr>
   {#if people&&opened===a.key}{#each a.ranges??[] as g (g.key)}<tr class="bg-muted/40"><td class="pl-6 text-sm">{g.name||'No range group'}</td><td class="num">{g.bills||''}</td><td class="num tabular-nums">{grams(g.weightMg)}</td>{@render accRow(g,true)}<td></td></tr>{/each}{/if}
  {:else}<tr><td colspan={cols+(people?1:0)} class="label">{people?(kind==='retail'?'No retail buyer in this period.':'No customer bought on an invoice in this period.'):`No ${kind==='retail'?'retail bills':'invoices'} in this period.`}</td></tr>{/each}
 </tbody></Table.Root></div>
{/snippet}
{#snippet stand(name:string,open:boolean)}<span class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium"><span class={['size-2 rounded-full',open?'bg-emerald-600':'bg-muted-foreground/50']} aria-hidden="true"></span><span translate="no">{name}</span> <span>{open?'Trading':'Not trading'}</span></span>{/snippet}
{#snippet moveCell(m:Move)}{#if m}<span class={['inline-flex items-center gap-1',m.trend==='rising'?'text-emerald-700':m.trend==='falling'?'text-red-700':'']}>{#if m.trend==='rising'}<TrendingUp class="size-3.5"/>{:else if m.trend==='falling'}<TrendingDown class="size-3.5"/>{/if}{m.trend||'—'}</span>{:else}—{/if}{/snippet}

<section class="grid gap-4">
 <div class="flex flex-wrap items-end justify-between gap-3">
  <div class="grid gap-0.5"><h2 class="text-xl font-semibold">{full?'AI insights':'Statistics'} · {store.metal}</h2><p class="label text-sm">{board&&!own?`${dateLabel(board.from)} – ${dateLabel(board.to)} · live, worked out ${new Date(board.generatedAt).toLocaleTimeString('en-IN',{hour:'2-digit',minute:'2-digit'})}`:'Sales, purchases, profit and what comes next, from your own bills.'}</p></div>
  {#if !own}<div class="flex flex-wrap items-end gap-2">
   <label class="field"><span class="label">Period</span><NativeSelect value={preset} onchange={e=>pick((e.currentTarget as HTMLSelectElement).value)}><option value="fy">This financial year</option><option value="month">This month</option><option value="30">Last 30 days</option><option value="90">Last 90 days</option><option value="365">Last 12 months</option><option value="custom">Choose dates</option></NativeSelect></label>
   {#if preset==='custom'}<label class="field"><span class="label">From</span><Input type="date" bind:value={from} max={to}/></label><label class="field"><span class="label">To</span><Input type="date" bind:value={to} min={from} max={today()}/></label><Button onclick={()=>load()} disabled={loading||!from||!to}>Show</Button>{/if}
   <Button variant="outline" onclick={()=>load()} disabled={loading} aria-label="Load again"><RefreshCw class={loading?'animate-spin':''}/></Button>
  </div>{/if}
 </div>

 <Tabs.Root value={tab} onValueChange={v=>open(v)} class="grid gap-4">
  <Tabs.List class="flex h-auto w-full justify-start gap-1 overflow-x-auto">{#each tabs as [value,label,Icon] (value)}<Tabs.Trigger {value} class="shrink-0 gap-1.5"><Icon class="size-4"/>{label}</Tabs.Trigger>{/each}</Tabs.List>

  {#if failed&&!board&&!own}<div class="grid justify-items-center gap-3 rounded-lg border px-4 py-10 text-center"><p class="font-medium">The figures could not be worked out</p><p class="label">{failed}</p><Button onclick={()=>load()}>Try again</Button></div>
  {:else if !board&&!own}<p class="label rounded-lg border px-4 py-10 text-center">Working out your figures…</p>{/if}

  {#if board}
  <Tabs.Content value="overview" class="grid gap-4">
   <!-- What came in and went out in the period: net sales (sales and retail less returns) against purchases, and the profit. -->
   <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
    {@render tile('Net sales',main(board.totals.netSalesFineMg,board.totals.netSalesAmountPaise),imit?`${board.totals.sales.count} bills and ${board.totals.retail.count} retail`:`${money(board.totals.netSalesAmountPaise)} · ${board.totals.sales.count} bills, ${board.totals.retail.count} retail`)}
    {@render tile('Purchases',main(board.totals.purchases.fineMg,board.totals.purchases.amountPaise),imit?`${board.totals.purchases.count} bills`:`${money(board.totals.purchases.amountPaise)} · ${board.totals.purchases.count} bills`)}
    {@render tile('Invoice profit',imit?money(board.profit.invoice.labourPaise):fine(board.profit.invoice.profitFineMg),imit?'Bills less what the stock cost':`Sold ${grams(board.profit.invoice.saleFineMg)} less ${grams(board.profit.invoice.costFineMg)} it cost`,board.profit.invoice.profitFineMg<0?'text-red-700':'')}
    {@render tile('Retail profit',money(board.profit.retail.profitPaise),imit?'Price less what the stock cost':`≈ ${fine(board.profit.retail.profitFineMg)} at the bills' fine rate`,board.profit.retail.profitPaise<0?'text-red-700':'')}
   </div>
   <div class="grid gap-3 sm:grid-cols-3">
    {@render tile('Sales bills',main(board.totals.sales.fineMg,board.totals.sales.amountPaise),`${money(board.totals.sales.amountPaise)} · ${grams(board.totals.sales.weightMg)} gross`)}
    {@render tile('Sales returns',main(board.totals.salesReturns.fineMg,board.totals.salesReturns.amountPaise),`${board.totals.salesReturns.count} returns`)}
    {@render tile('Retail bills',money(board.totals.retail.amountPaise),`${board.totals.retail.count} bills · ${grams(board.totals.retail.weightMg)}`)}
   </div>
   <div class="grid gap-3 rounded-lg border p-4">
    {@render head(ChartIcon,'Sales and purchases, day by day',imit?'In money. Sales are before returns; sales returns have a line of their own.':'In fine: what each day sold and bought. Sales are before returns; sales returns have a line of their own.')}
    <SeriesChart label="Sales, sales returns and purchases by day" xs={chartDays.map(d=>d.day)} series={[{name:'Sales',values:salesSeries,slot:1},{name:'Purchases',values:buySeries,slot:2},{name:'Sales returns',values:returnSeries,slot:3}]} format={fmtMain} dateOf={short}/>
   </div>
   <div class="grid gap-3 rounded-lg border p-4">
    {@render head(Coins,'Profit, day by day',imit?'Invoice and retail profit in money, after returns.':'Invoice fine profit and retail profit in fine, after returns.')}
    <SeriesChart label="Profit by day" xs={chartDays.map(d=>d.day)} series={[{name:'Profit',values:profitSeries,slot:3,bars:true}]} format={fmtMain} dateOf={short}/>
   </div>
   {#if pred}<div class="grid gap-3 sm:grid-cols-3">
    {#if pred.sales.ready}{@render tile('Sales, next 30 days',fmtMain(pred.sales.next30??0),`${Math.round(pred.sales.errors?.accuracyPct??0)}% accurate on the last ${pred.sales.errors?.days??0} days`)}{/if}
    {#if pred.profit.ready}{@render tile('Profit, next 30 days',fmtMain(pred.profit.next30??0),`${Math.round(pred.profit.errors?.accuracyPct??0)}% accurate on the last ${pred.profit.errors?.days??0} days`)}{/if}
    {#if pred.price.move}{const m=$derived(pred.price.move)}{@render tile(`${pred.price.metal} price`,rupees(m.last),[m.change7Pct!==null&&m.change7Pct!==undefined?`${pct(m.change7Pct)} in 7 days`:'',m.trend,pred.price.source].filter(Boolean).join(' · '))}{/if}
   </div>{/if}
  </Tabs.Content>

  <Tabs.Content value="profit" class="grid gap-4">
   <div class="rounded-lg border bg-muted/40 p-4 text-sm"><p><strong>How profit is counted.</strong> {#if imit}An invoice's profit is its amount less what its stock cost; a retail bill's is its price less what its stock cost.{:else}An invoice's fine profit is its net weight × (invoice touch + invoice wastage), less net weight × (the stock's touch + purchase wastage). A retail bill has a price, so its profit is in rupees, in two parts: the metal, net weight × ((retail touch + retail wastage) − (stock touch + the product's purchase wastage)) at the bill's fine rate; and the rate, what the line charged besides its metal less net weight × the product's purchase rate. Its fine beside it is that profit at the bill's fine rate.{/if} A line whose product is not in your products counts your default profit rate and wastage (Settings → Metal and weights). Invoices and retail bills are counted apart.</p></div>
   <div class="grid gap-3 sm:grid-cols-3">
    {@render tile('Total profit',imit?money(board.profit.totalPaise):fine(board.profit.totalFineMg),imit?'':`Invoices ${grams(board.profit.invoice.profitFineMg)} + retail ${grams(board.profit.retail.profitFineMg)}`)}
    {@render tile('Invoice profit',imit?money(board.profit.invoice.labourPaise):fine(board.profit.invoice.profitFineMg),`On ${grams(board.profit.invoice.weightMg)} net sold`)}
    {@render tile('Retail profit',money(board.profit.retail.profitPaise),imit?'':`≈ ${fine(board.profit.retail.profitFineMg)}`)}
   </div>
   {@render sidePick()}
   <ToggleGroup.Root type="single" value={by} onValueChange={v=>{if(v)by=v as typeof by}} variant="outline" class="justify-start"><ToggleGroup.Item value="ranges">By range group</ToggleGroup.Item><ToggleGroup.Item value="products">By product</ToggleGroup.Item><ToggleGroup.Item value="days">By day</ToggleGroup.Item></ToggleGroup.Root>
   {#if by==='days'}
    <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Day</th>{#if kind==='retail'}<th class="num">Retail sales</th><th class="num">Retail profit</th>{:else}<th class="num">Sales</th><th class="num">Sales returns</th><th class="num">Net sales</th><th class="num">Purchases</th><th class="num">Invoice profit</th>{/if}</tr></thead><tbody>
     {#each days.slice().reverse() as d (d.day)}<tr><td class="whitespace-nowrap">{dateLabel(d.day)}</td>{#if kind==='retail'}<td class="num tabular-nums">{money(d.retailAmountPaise)}</td><td class={['num tabular-nums',d.retailProfitPaise<0&&'text-red-700']}>{money(d.retailProfitPaise)}</td>{:else}<td class="num tabular-nums">{fmtMain(imit?d.salesAmountPaise:d.salesFineMg)}</td><td class="num tabular-nums">{fmtMain(imit?d.returnsAmountPaise:d.returnsFineMg)}</td><td class="num tabular-nums">{fmtMain(imit?d.salesAmountPaise-d.returnsAmountPaise:d.salesFineMg-d.returnsFineMg)}</td><td class="num tabular-nums">{imit?money(d.purchaseAmountPaise):grams(d.purchaseFineMg)}</td><td class={['num tabular-nums',(imit?d.labourPaise:d.profitFineMg)<0&&'text-red-700']}>{imit?money(d.labourPaise):grams(d.profitFineMg)}</td>{/if}</tr>{:else}<tr><td colspan="6" class="label">No bills in this period.</td></tr>{/each}
    </tbody></Table.Root></div>
   {:else}
    {const rows=$derived((by==='ranges'?side?.ranges:side?.products)??[])}
    {@render accTable(rows,by==='ranges'?'Range group':'Product',false)}
   {/if}
  </Tabs.Content>

  <Tabs.Content value="customers" class="grid gap-4">
   <div class="flex flex-wrap items-end justify-between gap-2">{@render head(Users,kind==='retail'?'Profit by retail buyer':'Profit by customer',kind==='retail'?'Each retail buyer’s bills and profit in the period, biggest first; open one to see it by range group.':'Each customer’s invoices and profit in the period, biggest first; open one to see it by range group.')}<Input class="max-w-64" placeholder={kind==='retail'?'Search buyers':'Search customers'} bind:value={who}/></div>
   {@render sidePick()}
   {@render accTable(people,kind==='retail'?'Buyer':'Customer',true)}
  </Tabs.Content>

  {#if full}<Tabs.Content value="predictions" class="grid gap-4">
   {#if !pred}<p class="label rounded-lg border px-4 py-10 text-center">Predictions are worked out for root and the people root lets use every model.</p>
   {:else}
   <div class="flex flex-wrap items-end justify-between gap-2">{@render head(CalendarClock,'Sales and profit forecast',`One model for every tab: ${fc?.method??'Holt-Winters'}. Tested day by day on your last days before it predicts the next 30. Sales returns are not counted: goods come back days after they were sold.`)}
    <ToggleGroup.Root type="single" value={series} onValueChange={v=>{if(v)series=v as typeof series}} variant="outline"><ToggleGroup.Item value="sales">Sales</ToggleGroup.Item><ToggleGroup.Item value="profit">Profit</ToggleGroup.Item></ToggleGroup.Root></div>
   {#if fc&&!fc.ready}<p class="label rounded-lg border px-4 py-8 text-center">{fc.daysOfHistory} days of bills so far; the forecast needs {fc.needDays??21}.</p>
   {:else if fc&&fcPoints}
    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
     {@render tile('Next 7 days',fmtMain(fc.next7??0),pred.measure==='fine'?'Fine':'Money')}
     {@render tile('Next 30 days',fmtMain(fc.next30??0),pred.price.nudged&&series==='sales'?'First days moved by the price trend':'')}
     {@render tile('Accuracy',`${Math.round(fc.errors?.accuracyPct??0)}%`,`100% less the weighted error (WAPE ${(fc.errors?.wapePct??0).toFixed(1)}%) over ${fc.errors?.days??0} days`)}
     {@render tile('Lean',signed(fc.errors?.bias??0,fmtMain),(fc.errors?.bias??0)>0?'A day sold more than predicted, on average':(fc.errors?.bias??0)<0?'A day sold less than predicted, on average':'No lean')}
    </div>
    <div class="grid gap-3 rounded-lg border p-4">
     {@render head(ChartIcon,'Actual, tested and expected','The last 60 days as they were, what the model said each of them the day before, and the next 30 days with their likely range (8 in 10).')}
     <SeriesChart label={`${series} forecast`} xs={fcPoints.xs} series={[{name:'Actual',values:fcPoints.actual,slot:1},{name:'Tested a day ahead',values:fcPoints.tested,slot:2},{name:'Expected',values:fcPoints.ahead,slot:1,dashed:true}]} band={{low:fcPoints.low,high:fcPoints.high}} format={fmtMain} dateOf={short}/>
    </div>
    <div class="grid gap-4 lg:grid-cols-2">
     <div class="grid content-start gap-3 rounded-lg border p-4">
      {@render head(Gauge,'Daily errors',series==='profit'?'Actual less predicted for each tested day: above zero it earned more than predicted.':'Actual less predicted for each tested day: above zero it sold more than predicted.')}
      <SeriesChart label="Daily forecast errors" xs={bt.map(b=>b.day)} series={[{name:'Error',values:bt.map(b=>b.error),slot:2,bars:true}]} format={v=>signed(v,fmtMain)} dateOf={short} height={180}/>
      <details><summary class="cursor-pointer text-sm font-medium">Every tested day</summary><div class="mt-2 max-h-80 overflow-auto"><Table.Root class="data-table w-full"><thead><tr><th>Day</th><th class="num">Actual</th><th class="num">Predicted</th><th class="num">Error</th></tr></thead><tbody>
       {#each bt.slice().reverse() as b (b.day)}<tr><td class="whitespace-nowrap">{dateLabel(b.day)}</td><td class="num tabular-nums">{fmtMain(b.actual)}</td><td class="num tabular-nums">{fmtMain(b.predicted)}</td><td class="num tabular-nums">{signed(b.error,fmtMain)}</td></tr>{/each}
      </tbody></Table.Root></div></details>
      <dl class="facts"><div><dt>Average error (MAE)</dt><dd>{fmtMain(fc.errors?.mae??0)}</dd></div><div><dt>Root mean square</dt><dd>{fmtMain(fc.errors?.rmse??0)}</dd></div><div><dt>Weighted error</dt><dd>{(fc.errors?.wapePct??0).toFixed(1)}%</dd></div></dl>
     </div>
     <div class="grid content-start gap-3 rounded-lg border p-4">
      {@render head(CalendarClock,'Weekly errors','Each of the last weeks summed: how far off a whole week was.')}
      <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th>Week</th><th class="num">Actual</th><th class="num">Predicted</th><th class="num">Error</th></tr></thead><tbody>
       {#each (fc.weeks??[]).slice().reverse() as w (w.from)}<tr><td class="whitespace-nowrap">{short(w.from)} – {short(w.to)}</td><td class="num tabular-nums">{fmtMain(w.actual)}</td><td class="num tabular-nums">{fmtMain(w.predicted)}</td><td class={['num tabular-nums',Math.abs(w.error)>Math.max(w.actual,1)*0.3&&'font-semibold text-amber-700']}>{signed(w.error,fmtMain)}</td></tr>{/each}
      </tbody></Table.Root></div>
     </div>
    </div>
    <details class="rounded-lg border p-4"><summary class="cursor-pointer font-medium">Every expected day</summary>
     <div class="mt-3 overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th>Day</th><th class="num">Expected</th><th class="num">Likely from</th><th class="num">Likely to</th></tr></thead><tbody>
      {#each fc.future??[] as f (f.day)}<tr><td>{dateLabel(f.day)}</td><td class="num tabular-nums">{fmtMain(f.value)}</td><td class="num tabular-nums">{fmtMain(f.low)}</td><td class="num tabular-nums">{fmtMain(f.high)}</td></tr>{/each}
     </tbody></Table.Root></div>
    </details>
   {/if}
   <!-- The metal's price and the market factors: each one's move and how its daily change has shown in the next day's sales. -->
   <div class="grid gap-3 rounded-lg border p-4">
    {@render head(TrendingUp,`${pred.price.metal} price and sales`,pred.price.source?`${pred.price.source}. A strong effect (20 or more days, correlation 0.2 or more) moves the first forecast days.`:'No price kept yet: the rates are read every minute from now on.')}
    {#if pred.price.points.length}<SeriesChart label={`${pred.price.metal} price`} xs={pred.price.points.map(p=>p.day)} series={[{name:'Close',values:pred.price.points.map(p=>p.close),slot:1}]} format={rupees} dateOf={short} zero={false} height={180}/>{/if}
    <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th>Factor</th><th class="num">Last</th><th class="num">1 day</th><th class="num">7 days</th><th class="num">30 days</th><th>Trend</th><th class="num">Effect on next day's sales</th></tr></thead><tbody>
     {#each [{key:'metal',name:`${pred.price.metal} (forecast price)`,move:pred.price.move,effect:pred.price.effect,days:pred.price.points.length},...pred.factors] as f (f.key)}<tr><td class="font-medium">{f.name}</td><td class="num tabular-nums">{f.move?f.move.last.toLocaleString('en-IN',{maximumFractionDigits:2}):'—'}</td><td class="num">{pct(f.move?.change1Pct)}</td><td class="num">{pct(f.move?.change7Pct)}</td><td class="num">{pct(f.move?.change30Pct)}</td><td>{@render moveCell(f.move)}</td><td class="num">{f.effect.days?`${(f.effect.corr??0).toFixed(2)} over ${f.effect.days} days${f.effect.strong?` · ${pct(f.effect.slopePct,2)} sales per 1% move`:' · not clear'}`:'Too few days'}</td></tr>{/each}
    </tbody></Table.Root></div>
   </div>
   {/if}
  </Tabs.Content>{/if}
  {/if}

  <Tabs.Content value="market" class="grid gap-4">
   {@render head(ChartIcon,'Market rates','Read every minute on the server: MCX gold and silver (Moneycontrol), and gold and silver futures, Comex gold and silver, USD/INR spot and platinum from two bullion feeds (Aadinath, Pritam). Outside trading hours the price is kept too, marked as not trading.')}
   {#if ratesFailed&&!rates}<p class="label rounded-lg border px-4 py-8 text-center">{ratesFailed}</p>
   {:else if !rates}<p class="label rounded-lg border px-4 py-8 text-center">Loading rates…</p>
   {:else}
    <!-- How the markets stand now, and when MCX next opens or closes. -->
    <div class="flex flex-wrap items-center gap-2 text-sm">{@render stand('MCX',rates.market.mcx)}{@render stand('COMEX',rates.market.world)}{#if rates.market.turns}<span class="label">{rates.market.mcx?'MCX closes':'MCX opens'} {when(rates.market.turns)}</span>{/if}{#if rates.market.holiday}<span class="label">· <span>{rates.market.holiday}</span></span>{/if}</div>
    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-5">{#each Object.keys(rates.names) as k (k)}{const l=$derived(latestOf(k))}<button type="button" class={['min-w-0 rounded-lg border p-3 text-left hover:bg-muted',rateKey===k&&'border-foreground']} onclick={()=>rateKey=k}><div class="label truncate text-xs">{rates.names[k]}</div><div class="mt-1 text-lg font-semibold tabular-nums">{l?l.v.toLocaleString('en-IN',{maximumFractionDigits:2}):'—'}</div>{#if l}<div class="label text-[11px]">{l.src} · {when(l.at)}</div>{/if}</button>{/each}</div>
    <div class="grid gap-3 rounded-lg border p-4">
     <div class="flex flex-wrap items-center justify-between gap-2"><h3 class="font-semibold">{rates.names[rateKey]??rateKey}</h3><ToggleGroup.Root type="single" value={rateDays} onValueChange={v=>{if(v)rateDays=v}} variant="outline"><ToggleGroup.Item value="1">Today</ToggleGroup.Item><ToggleGroup.Item value="7">7 days</ToggleGroup.Item><ToggleGroup.Item value="30">30 days</ToggleGroup.Item></ToggleGroup.Root></div>
     {#if ratePts}<SeriesChart label={`${rates.names[rateKey]??rateKey} price`} xs={ratePts.map(p=>String(p[0]))} series={[{name:'Trading',values:ratesOpen,slot:1},{name:'Not trading',values:ratesShut,slot:0,dashed:true}]} format={v=>v.toLocaleString('en-IN',{maximumFractionDigits:2})} dateOf={x=>when(Number(x))} zero={false}/>
     {:else}<Skeleton class="h-56 rounded-md"/>{/if}
     {#if ratePts&&!ratePts.length}<p class="label">No rates kept yet: the first are read within a minute of the server starting.</p>{/if}
    </div>
    {#if rates.market.days.length}<div class="grid gap-3 rounded-lg border p-4">
     <div class="flex flex-wrap items-start justify-between gap-2">{@render head(CalendarOff,'Market holidays ahead','The days MCX and the world’s metal markets do not trade as usual. Predictions count trading days only.')}<a class="text-sm underline underline-offset-4" href="/ai?tab=layers&m=market_days">All of them</a></div>
     <ul class="grid gap-x-6 text-sm sm:grid-cols-2">{#each rates.market.days.slice(0,8) as d (d.ex+d.day)}<li class="flex min-w-0 items-baseline justify-between gap-3 border-b py-1.5"><span class="min-w-0 truncate"><span class="tabular-nums">{`${short(d.day)} · `}</span><span>{d.name}</span></span><span class="label shrink-0 text-xs">{d.ex==='MCX'?'MCX':cities[d.ex]??d.ex} · {d.closed?'Closed':d.to?`${minute(d.from)} – ${minute(d.to)}`:'Holiday'}</span></li>{/each}</ul>
    </div>{/if}
   {/if}
  </Tabs.Content>

  <Tabs.Content value="layers">
   {#if tab==='layers'}{#await StatLayers() then L}<L.default {store}/>{/await}{/if}
  </Tabs.Content>

  <Tabs.Content value="deepdive">
   {#if tab==='deepdive'}{#await DeepDive() then D}<D.default {store}/>{/await}{/if}
  </Tabs.Content>

  <Tabs.Content value="models">
   {#if tab==='models'}{#await AiModels then M}<M.default {store} only={['demand','patterns','reorder','customers','models']}/>{/await}{/if}
  </Tabs.Content>
 </Tabs.Root>
</section>
