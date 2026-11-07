<script lang="ts">
 import { onMount } from 'svelte';
 import { BrainCircuit, CalendarClock, CircleAlert, Copy, FileDown, Info, MessageCircle, PackageSearch, Phone, Repeat, ShieldAlert, ShoppingCart, Sparkles, TrendingDown, TrendingUp, TriangleAlert, Users } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { addDays, customerInsights, detectAnomalies, forecastSales, groupDemand, predictDemand, reorderPlan, seasonAhead, segments, weekdays, type Anomaly, type AnomalyKind, type Measure, type Segment, type Trend } from '$lib/ai';
 import { dateLabel, grams, money, today, type Audit } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // AnnexPrime AI (ai.ts): what will sell and when, what to buy and how much, sales ahead, what looks wrong, and who buys what.
 // Everything is worked out here, from the bills of the metal the app works in; nothing is sent anywhere. Owners and
 // administrators also get stock adjustments and deleted bills from the activity log.
 let {store}:{store:WorkspaceStore}=$props();
 const tabs=[['overview','Overview',Sparkles],['demand','Demand',TrendingUp],['reorder','Reordering',ShoppingCart],['forecast','Sales forecast',CalendarClock],['anomalies','Anomalies',ShieldAlert],['customers','Customers',Users]] as const;
 type Tab=(typeof tabs)[number][0];
 let tab=$derived<Tab>((tabs.find(t=>t[0]===route.query.get('tab'))?.[0])??'overview');
 const open=(t:Tab)=>go(`/ai${t==='overview'?'':`?tab=${t}`}`,true);
 let admin=$derived(!!store.user&&['owner','admin'].includes(store.user.role));
 let records=$derived(store.view);
 const few=8;
 let all=$state<Record<string,boolean>>({});
 const cap=<T,>(key:string,list:T[])=>all[key]?list:list.slice(0,few);

 // Stock adjustments and deleted bills of the last six months, from the activity log (owners and administrators read it).
 let audit=$state<Audit[]>([]);
 onMount(()=>{if(!admin)return;const from=addDays(today(),-180);
  const read=async(action:string,most:number)=>{const out:Audit[]=[];for(let page=1;page<=most;page++){const r=await api<{data:Audit[];total:number}>(`/audit?action=${encodeURIComponent(action)}&from=${from}&limit=200&page=${page}`);out.push(...r.data);if(!r.data.length||out.length>=r.total)break}return out};
  Promise.all([read('adjusted stock',3),read('deleted invoices',1),read('deleted retail',1),read('deleted payments',1)]).then(lists=>audit=lists.flat()).catch(()=>{/* the rest still shows */})});

 // The models. Weight drives demand (its festival months too); the forecast shows the measure chosen.
 let measure=$state<Measure>('amount');
 let byWeight=$derived(forecastSales(records,'weight'));
 let forecast=$derived(measure==='weight'?byWeight:forecastSales(records,'amount'));
 let demand=$derived(predictDemand(records,seasonAhead(byWeight.factors)));
 let selling=$derived(demand.filter(d=>d.perDay>0).sort((a,b)=>b.prob7-a.prob7||b.next30-a.next30));
 let groups=$derived(groupDemand(demand));
 let lead=$state(7);let cover=$state(30);let service=$state(95);
 let plan=$derived(reorderPlan(records,demand,{lead:Math.max(1,Number(lead)||7),cover:Number(cover),service:Number(service)}));
 let toOrder=$derived(plan.filter(r=>r.qty>0));let over=$derived(plan.filter(r=>r.urgency==='over'));
 let viewIds=$derived(new Set(records.map(r=>r.id)));
 let found=$derived(detectAnomalies(records,audit.filter(a=>a.action!=='adjusted stock'||viewIds.has(a.recordId)),{money,grams}));
 let people=$derived(customerInsights(records));

 // Anomalies someone checked stay checked on this browser, per company.
 const reviewKey=()=>`annexprime-ai-reviewed-${store.company.id}`;
 let reviewed=$state<string[]>((()=>{try{return JSON.parse(localStorage.getItem(`annexprime-ai-reviewed-${store.company.id}`)||'[]')}catch{return []}})());
 function review(a:Anomaly,done=true){reviewed=done?[...reviewed,a.id].slice(-2000):reviewed.filter(x=>x!==a.id);try{localStorage.setItem(reviewKey(),JSON.stringify(reviewed))}catch{/* lasts this visit */}}
 let kind=$state<''|AnomalyKind>('');let showReviewed=$state(false);
 let open_=$derived(found.filter(a=>!reviewed.includes(a.id)));
 let listed=$derived(found.filter(a=>(showReviewed||!reviewed.includes(a.id))&&(!kind||a.kind===kind)));
 const kinds:[AnomalyKind,string][]=[['duplicate','Duplicates'],['stock','Stock'],['suspicious','Suspicious']];

 let segment=$state<''|Segment>('');let who=$state('');
 let customers=$derived(people.list.filter(c=>(!segment||c.segment===segment)&&(!who.trim()||`${c.name} ${c.phone}`.toLowerCase().includes(who.trim().toLowerCase()))));
 let due=$derived(people.list.filter(c=>c.due).sort((a,b)=>(a.nextDate??'').localeCompare(b.nextDate??'')));
 let atRisk=$derived(people.list.filter(c=>c.segment==='atRisk'||c.segment==='cantLose'));

 const pct=(x:number)=>`${Math.round(x*100)}%`;
 const show=(v:number)=>measure==='amount'?money(Math.round(v)):grams(Math.round(v));
 const showRange=(r:{low:number;high:number})=>`${show(r.low)} – ${show(r.high)}`;
 const lasts=(days:number)=>!Number.isFinite(days)?'—':days<1?'Under a day':`${Math.floor(days)} day${Math.floor(days)===1?'':'s'}`;
 const trendWords:Record<Trend,string>={rising:'Rising',falling:'Falling',steady:'Steady',new:'New demand','':''};
 const nextSale=(d:{nextIn:number|null})=>d.nextIn===null?'Unlikely soon':d.nextIn===0?'Due now':`In about ${d.nextIn} day${d.nextIn===1?'':'s'}`;
 const ago=(days:number)=>days===0?'Today':days===1?'Yesterday':`${days} days ago`;
 const tel=(p:string)=>`tel:${p.replace(/[^\d+]/g,'')}`;
 const wa=(p:string)=>{const d=p.replace(/\D/g,'');return `https://wa.me/${d.length===10?'91'+d:d}`};

 // The briefing: the few things worth knowing today, in words.
 let briefing=$derived.by(()=>{const out:{text:string;tab:Tab}[]=[];
  if(forecast.ready){const c=forecast.change;out.push({tab:'forecast',text:`Expect about ${show(forecast.next30.value)} of ${store.metal.toLowerCase()} sales in the next 30 days${c!==null?`, ${Math.abs(Math.round(c*100))}% ${c>=0?'more':'less'} than the last 30`:''}.`})}
  const week=selling.filter(d=>d.prob7>=0.5);
  if(week.length)out.push({tab:'demand',text:`${week.length} product${week.length===1?' is':'s are'} likely to sell this week, led by ${week.slice(0,3).map(d=>d.product.name).join(', ')}.`});
  const now=plan.filter(r=>r.urgency==='now');
  if(toOrder.length)out.push({tab:'reorder',text:`${toOrder.length} product${toOrder.length===1?' needs':'s need'} buying${now.length?`, ${now.length} now`:''}: about ${grams(toOrder.reduce((s,r)=>s+r.qty,0))} in all.`});
  const high=open_.filter(a=>a.level==='high');
  if(open_.length)out.push({tab:'anomalies',text:`${open_.length} thing${open_.length===1?'':'s'} to check${high.length?`, ${high.length} serious`:''}, such as ${open_[0].title.toLowerCase()}.`});
  if(due.length)out.push({tab:'customers',text:`${due.length} customer${due.length===1?' is':'s are'} due to buy again soon; ${atRisk.length} regular${atRisk.length===1?'':'s'} ${atRisk.length===1?'has':'have'} gone quiet.`});
  const best=forecast.weekday.indexOf(Math.max(...forecast.weekday));
  if(forecast.weekday.some(v=>v>0))out.push({tab:'forecast',text:`${weekdays[best]} is your busiest day of the week.`});
  return out});

 // The forecast chart: the last 26 weeks and the next 13, by week, so single big days do not hide the trend.
 let weeks=$derived.by(()=>{const h=forecast.history.slice(-182),past=[] as {label:string;actual?:number;forecast?:number;low?:number;high?:number}[];
  for(let i=h.length%7;i<h.length;i+=7){const part=h.slice(i,i+7);past.push({label:part[0].date,actual:part.reduce((s,p)=>s+p.value,0)})}
  const ahead=[] as typeof past;for(let i=0;i+7<=Math.min(91,forecast.days.length);i+=7){const part=forecast.days.slice(i,i+7),value=part.reduce((s,p)=>s+p.value,0),spread=Math.sqrt(part.reduce((s,p)=>s+(p.high-p.value)**2,0));ahead.push({label:part[0].date,forecast:value,low:Math.max(0,value-spread),high:value+spread})}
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
 const axis=(v:number)=>measure==='amount'?new Intl.NumberFormat('en-IN',{style:'currency',currency:'INR',notation:'compact',maximumFractionDigits:1}).format(v/100):`${Math.round(v/1000).toLocaleString('en-IN')} g`;
 function track(e:MouseEvent){const box=(e.currentTarget as HTMLElement).getBoundingClientRect();hover=Math.round((e.clientX-box.left)/box.width*(weeks.length-1))}
 const monthName=(ym:string)=>new Intl.DateTimeFormat('en-IN',{month:'short',year:'2-digit',timeZone:'UTC'}).format(new Date(ym+'-01T00:00:00Z'));
 let monthTop=$derived(nice(Math.max(1,...forecast.months.map(m=>Math.max(m.actual??0,m.high??m.forecast??0)))));
 let dayTop=$derived(Math.max(1,...forecast.weekday));

 function reorderCSV(){const rows=[['Product','Code','Group','Status','Stock (g)','Open orders (g)','Sells a day (g)','Reorder point (g)','Order (g)','Last supplier','Last bought'],...toOrder.map(r=>[r.d.product.name,r.d.product.code,r.d.product.group,r.urgency==='now'?'Order now':'Order soon',(r.d.stock/1000).toFixed(3),(r.committed/1000).toFixed(3),(r.d.perDay/1000).toFixed(3),(r.point/1000).toFixed(3),(r.qty/1000).toFixed(3),r.supplier?.name??'',r.supplier?.date??''])];
  const csv=rows.map(r=>r.map(v=>`"${String(v??'').replaceAll('"','""')}"`).join(',')).join('\r\n');
  const a=Object.assign(document.createElement('a'),{href:URL.createObjectURL(new Blob(['﻿'+csv],{type:'text/csv'})),download:`reorder-${store.metal.toLowerCase()}-${today()}.csv`});a.click();setTimeout(()=>URL.revokeObjectURL(a.href),2000)}
 async function copyList(){try{await navigator.clipboard.writeText(toOrder.map(r=>`${r.d.product.name}${r.d.product.code?` (${r.d.product.code})`:''}: ${grams(r.qty)}`).join('\n'));toast.success('Order list copied')}catch{toast.error('Could not copy')}}
</script>

{#snippet head(Icon:typeof Users,title:string,note:string)}<div class="flex items-start gap-2.5"><Icon class="mt-0.5 size-4 shrink-0"/><div><h2 class="font-semibold">{title}</h2><p class="label">{note}</p></div></div>{/snippet}
{#snippet more(key:string,total:number)}{#if total>few}<button type="button" class="label w-full border-t px-4 py-2 text-center hover:bg-muted hover:text-black" onclick={()=>all[key]=!all[key]}>{all[key]?'Show fewer':`Show all ${total}`}</button>{/if}{/snippet}
{#snippet tile(label:string,value:string,sub:string)}<div class="rounded-lg border p-4"><div class="label">{label}</div><div class="mt-1 text-2xl font-semibold tabular-nums">{value}</div><div class="label mt-1">{sub}</div></div>{/snippet}
{#snippet level(l:Anomaly['level'])}<span class={['inline-flex shrink-0 items-center gap-1 text-xs font-semibold',l==='high'?'text-destructive':l==='medium'?'text-amber-700':'text-muted-foreground']}>{#if l==='high'}<TriangleAlert class="size-3.5"/>Serious{:else if l==='medium'}<CircleAlert class="size-3.5"/>Check{:else}<Info class="size-3.5"/>Note{/if}</span>{/snippet}
{#snippet trend(t:Trend)}{#if t}<span class={['inline-flex items-center gap-1 text-xs',t==='falling'?'text-muted-foreground':'font-medium']}>{#if t==='falling'}<TrendingDown class="size-3.5"/>{:else}<TrendingUp class="size-3.5"/>{/if}{trendWords[t]}</span>{/if}{/snippet}
{#snippet empty(text:string)}<p class="label px-4 py-3">{text}</p>{/snippet}

<div class="grid gap-6">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <p class="label flex max-w-3xl items-start gap-2"><BrainCircuit class="mt-0.5 size-4 shrink-0"/>AnnexPrime AI learns from your {store.metal.toLowerCase()} bills on this device: nothing leaves it. It is a guide; check before you act.</p>
 </div>
 <div class="no-scrollbar -mx-1 flex gap-1 overflow-x-auto px-1" role="tablist" aria-label="AI insights">
  {#each tabs as [t,label,Icon] (t)}<button type="button" role="tab" aria-selected={tab===t} class={['inline-flex shrink-0 items-center gap-1.5 rounded-md px-3 py-1.5 text-sm font-medium',tab===t?'bg-black text-white':'text-muted-foreground hover:bg-muted hover:text-black']} onclick={()=>open(t)}><Icon class="size-4"/>{label}{#if t==='anomalies'&&open_.length}<span class={['grid min-w-5 place-items-center rounded-full px-1 text-xs tabular-nums',tab===t?'bg-white text-black':'bg-muted text-black']}>{open_.length}</span>{/if}</button>{/each}
 </div>

 {#if tab==='overview'}
  <section class="rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Sparkles,'Today\'s briefing','What the models see in your bills, most useful first.')}</div>
   <ul>{#each briefing as b,i (i)}<li class="border-b last:border-0"><button type="button" class="flex w-full items-start gap-3 px-4 py-3 text-left hover:bg-muted" onclick={()=>open(b.tab)}><span class="label tabular-nums">{i+1}</span><span class="flex-1">{b.text}</span><span class="label shrink-0">Open</span></button></li>{:else}<li>{@render empty('Not enough bills yet. Insights start once there are a couple of weeks of sales.')}</li>{/each}</ul>
  </section>
  <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
   {@render tile('Next 30 days',forecast.ready?show(forecast.next30.value):'—',forecast.ready?`Likely ${showRange(forecast.next30)}`:'Needs two weeks of sales')}
   {@render tile('To buy',String(toOrder.length),toOrder.length?`${grams(toOrder.reduce((s,r)=>s+r.qty,0))} in all`:'Stock covers the coming weeks')}
   {@render tile('To check',String(open_.length),`${open_.filter(a=>a.level==='high').length} serious`)}
   {@render tile('Due to buy',String(due.length),`Customers, next two weeks`)}
  </div>
  <details class="rounded-lg border px-4 py-3"><summary class="cursor-pointer font-medium">How the models work</summary>
   <ul class="label mt-2 grid list-disc gap-1.5 pl-5">
    <li><b>Sales forecast:</b> Holt-Winters exponential smoothing on daily sales with a weekly pattern, a trend that flattens out, and festival and wedding months once 13 months of bills exist. It is tested on the last four weeks held back; that score is its accuracy.</li>
    <li><b>Demand:</b> Croston's method for each product, made for pieces that sell now and then: it learns the usual size of a sale and the days between sales. Demand that stopped long ago fades.</li>
    <li><b>Reordering:</b> stock for the days until new stock arrives, plus safety stock for a busier spell at your service level; open customer orders count as already sold.</li>
    <li><b>Anomalies:</b> repeated bills and payments, stock checks off the books, stock changes far bigger than usual, rates off the day's, big discounts, cash of ₹2,00,000 or more from one person in a day, bills typed in late or at night, deleted bills.</li>
    <li><b>Customers:</b> RFM scores (how lately, how often, how much) in fifths, the usual gap between visits, the chance they drift away, and product groups bought together.</li>
   </ul>
  </details>

 {:else if tab==='forecast'}
  <div class="flex flex-wrap items-center justify-between gap-3">
   <p class="label">{store.metal} sales from issued sales and retail bills, less returns, with tax. The range holds 8 in 10 likely outcomes.</p>
   <div class="flex rounded-lg border p-0.5" role="radiogroup" aria-label="Measure">{#each [['amount','Amount'],['weight','Weight']] as [v,text] (v)}<button type="button" role="radio" aria-checked={measure===v} class={['rounded-md px-2.5 py-1 text-sm font-medium',measure===v?'bg-black text-white':'text-muted-foreground hover:bg-muted hover:text-black']} onclick={()=>measure=v as Measure}>{text}</button>{/each}</div>
  </div>
  {#if !forecast.ready}<p class="rounded-lg border px-4 py-6 text-center">The forecast starts once there are two weeks of {store.metal.toLowerCase()} sales.</p>
  {:else}
   <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
    {@render tile('Next 7 days',show(forecast.next7.value),showRange(forecast.next7))}
    {@render tile('Next 30 days',show(forecast.next30.value),forecast.change!==null?`${forecast.change>=0?'+':''}${Math.round(forecast.change*100)}% on the last 30 days`:showRange(forecast.next30))}
    {@render tile('Next 90 days',show(forecast.next90.value),showRange(forecast.next90))}
    {@render tile('Accuracy',forecast.accuracy!==null?pct(forecast.accuracy):'—',forecast.accuracy!==null?'On the last 4 weeks, held back':'Needs 3 months of sales')}
   </div>
   <section class="min-w-0 rounded-lg border">
    <div class="border-b px-4 py-3">{@render head(TrendingUp,'Weekly sales and forecast','The last 26 weeks, and the next 13 with their likely range.')}</div>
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
       {#if hover>=0&&weeks[hover]}{@const w=weeks[hover]}
        <span class="pointer-events-none absolute size-2.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white bg-black" style:left={`${x(hover)/W*100}%`} style:top={`${y(w.actual??w.forecast??0)/H*100}%`}></span>
        <div class="pointer-events-none absolute top-0 z-10 grid min-w-44 gap-0.5 rounded-md border bg-white px-3 py-2 text-xs shadow-md" style:left={`${x(hover)/W*100}%`} style:transform={`translateX(${hover<4?'0':hover>weeks.length-5?'-100%':'-50%'})`}>
         <div class="font-medium">Week of {dateLabel(w.label)}</div>
         {#if w.actual!==undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Sales</span><span class="tabular-nums">{show(w.actual)}</span></div>{/if}
         {#if w.forecast!==undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Forecast</span><span class="tabular-nums">{show(w.forecast)}</span></div><div class="flex justify-between gap-4"><span class="text-muted-foreground">Likely</span><span class="tabular-nums">{show(w.low!)} – {show(w.high!)}</span></div>{/if}
        </div>
       {/if}
      </div>
     </div>
     <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
      <span class="label inline-flex items-center gap-1.5"><span class="h-0.5 w-5 bg-black"></span>Sales</span>
      <span class="label inline-flex items-center gap-1.5"><span class="w-5 border-t-2 border-dashed border-black"></span>Forecast</span>
      <span class="label inline-flex items-center gap-1.5"><span class="h-3 w-5 rounded-sm bg-neutral-200"></span>Likely range</span>
      <details class="ml-auto"><summary class="label cursor-pointer hover:text-black">Show as a table</summary>
       <table class="data-table mt-2 w-full"><thead><tr><th>Week of</th><th class="num">Sales</th><th class="num">Forecast</th><th class="num">Likely range</th></tr></thead><tbody>{#each weeks as w (w.label)}<tr><td>{dateLabel(w.label)}</td><td class="num">{w.actual!==undefined?show(w.actual):'—'}</td><td class="num">{w.forecast!==undefined?show(w.forecast):'—'}</td><td class="num">{w.forecast!==undefined?`${show(w.low!)} – ${show(w.high!)}`:'—'}</td></tr>{/each}</tbody></table>
      </details>
     </div>
    </div>
   </section>
   <div class="grid gap-6 lg:grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)]">
    <section class="min-w-0 rounded-lg border">
     <div class="border-b px-4 py-3">{@render head(CalendarClock,'By month',forecast.festival?'Festival and wedding months are in the forecast.':'Festival months join the forecast once 13 months of bills exist.')}</div>
     <ol class="grid gap-2 p-4">{#each forecast.months as m (m.month)}<li class="grid grid-cols-[3.5rem_minmax(0,1fr)_auto] items-center gap-3 text-sm">
      <span class={['label',m.month===today().slice(0,7)&&'font-semibold text-foreground']}>{monthName(m.month)}</span>
      <span class="relative block h-3 overflow-hidden rounded-full bg-muted">{#if m.forecast!==undefined}<span class="absolute inset-y-0 left-0 rounded-full border border-dashed border-muted-foreground bg-[repeating-linear-gradient(135deg,var(--input)_0_2px,transparent_2px_6px)]" style:width={`${m.forecast/monthTop*100}%`}></span>{/if}{#if m.actual}<span class="absolute inset-y-0 left-0 rounded-full bg-black" style:width={`${m.actual/monthTop*100}%`}></span>{/if}</span>
      <span class="text-right tabular-nums">{m.forecast!==undefined?`${show(m.forecast)}`:show(m.actual??0)}{#if m.forecast!==undefined}<span class="label block">{m.actual?'so far + forecast':'forecast'}</span>{/if}</span>
     </li>{/each}</ol>
    </section>
    <section class="min-w-0 rounded-lg border">
     <div class="border-b px-4 py-3">{@render head(CalendarClock,'By day of the week','Average sales a day, the last six months.')}</div>
     <ol class="grid gap-2 p-4">{#each weekdays as d,i (d)}<li class="grid grid-cols-[6rem_minmax(0,1fr)_auto] items-center gap-3 text-sm"><span>{d}</span><span class="block h-2 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${forecast.weekday[i]/dayTop*100}%`}></span></span><span class="tabular-nums">{show(forecast.weekday[i])}</span></li>{/each}</ol>
    </section>
   </div>
   <p class="label">Model: {forecast.method}.</p>
  {/if}

 {:else if tab==='demand'}
  <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
   {@render tile('Likely to sell this week',String(selling.filter(d=>d.prob7>=0.5).length),'Products, 1 in 2 chance or better')}
   {@render tile('Expected next 30 days',grams(Math.round(selling.reduce((s,d)=>s+d.next30,0))),'Net weight, all products')}
   {@render tile('Rising',String(selling.filter(d=>d.trend==='rising'||d.trend==='new').length),'Selling faster than before')}
   {@render tile('Falling',String(selling.filter(d=>d.trend==='falling').length),'Selling slower than before')}
  </div>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(TrendingUp,'What will sell, and when','Each product\'s chance of a sale, from how often and how much it sold over the last year.')}</div>
   <div class="overflow-x-auto"><table class="data-table w-full"><thead><tr><th class="pl-4">Product</th><th class="num">This week</th><th class="num">This month</th><th>Next sale</th><th class="num">Next 30 days</th><th>Trend</th><th class="num pr-4">Stock lasts</th></tr></thead><tbody>
    {#each cap('selling',selling) as d (d.product.id)}<tr><td class="pl-4"><a href={`/products/${d.product.id}`} class="font-medium hover:underline">{d.product.name}</a><div class="label">{[d.product.code,d.product.group].filter(Boolean).join(' · ')}</div></td>
     <td class="num"><span class="inline-flex items-center gap-2"><span class="hidden h-1.5 w-12 overflow-hidden rounded-full bg-muted sm:block"><span class="block h-full bg-black" style:width={pct(d.prob7)}></span></span>{pct(d.prob7)}</span></td><td class="num">{pct(d.prob30)}</td><td>{nextSale(d)}<div class="label">{d.lastSold?`Last ${dateLabel(d.lastSold)}`:''}</div></td><td class="num">{grams(Math.round(d.next30))}</td><td>{@render trend(d.trend)}</td><td class={['num pr-4',d.cover<15&&'font-semibold']}>{d.stock<=0?'Out of stock':lasts(d.cover)}</td></tr>
    {:else}<tr><td colspan="7">{@render empty('No product sold in the last year.')}</td></tr>{/each}
   </tbody></table></div>
   {@render more('selling',selling.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(PackageSearch,'By product group','Expected sales in the next 30 days against stock.')}</div>
   <div class="overflow-x-auto"><table class="data-table w-full"><thead><tr><th class="pl-4">Group</th><th class="num">Products selling</th><th class="num">Next 30 days</th><th class="num">Stock</th><th class="num pr-4">Rising</th></tr></thead><tbody>
    {#each cap('groups',groups) as g (g.group)}<tr><td class="pl-4 font-medium">{g.group}</td><td class="num">{g.products}</td><td class="num">{grams(Math.round(g.next30))}</td><td class={['num',g.stock<g.next30&&'font-semibold text-destructive']}>{grams(g.stock)}</td><td class="num pr-4">{g.rising||'—'}</td></tr>
    {:else}<tr><td colspan="5">{@render empty('No sales to group yet.')}</td></tr>{/each}
   </tbody></table></div>
   {@render more('groups',groups.length)}
  </section>

 {:else if tab==='reorder'}
  <div class="flex flex-wrap items-end gap-3 rounded-lg border p-4">
   <label class="field w-36"><span class="label">New stock arrives in (days)</span><Input type="number" min="1" max="120" inputmode="numeric" bind:value={lead}/></label>
   <label class="field w-40"><span class="label">Order enough for</span><select class="select" bind:value={cover}>{#each [15,30,45,60,90] as d (d)}<option value={d}>{d} days</option>{/each}</select></label>
   <label class="field w-44"><span class="label">Never run out on</span><select class="select" bind:value={service}><option value={90}>9 days in 10</option><option value={95}>19 days in 20</option><option value={99}>99 days in 100</option></select></label>
   <div class="ml-auto flex flex-wrap gap-2"><Button variant="outline" disabled={!toOrder.length} onclick={copyList}><Copy data-icon="inline-start"/>Copy list</Button><Button variant="outline" disabled={!toOrder.length} onclick={reorderCSV}><FileDown data-icon="inline-start"/>CSV</Button></div>
  </div>
  <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
   {@render tile('Order now',String(plan.filter(r=>r.urgency==='now').length),'Would run out before new stock arrives')}
   {@render tile('Order soon',String(plan.filter(r=>r.urgency==='soon').length),'At or below the reorder point')}
   {@render tile('Weight to buy',grams(toOrder.reduce((s,r)=>s+r.qty,0)),`For ${cover} days after it arrives`)}
   {@render tile('Overstocked',String(over.length),'Over six months of stock')}
  </div>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(ShoppingCart,'What to buy, and how much','Stock less open customer orders, against what sells while new stock is on its way. Rounded up to whole grams.')}</div>
   <div class="overflow-x-auto"><table class="data-table w-full"><thead><tr><th class="pl-4">Product</th><th>When</th><th class="num">Stock</th><th class="num">Open orders</th><th class="num">Sells a day</th><th class="num">Reorder at</th><th class="num">Buy</th><th class="pr-4">Last bought from</th></tr></thead><tbody>
    {#each cap('order',toOrder) as r (r.d.product.id)}<tr><td class="pl-4"><a href={`/products/${r.d.product.id}`} class="font-medium hover:underline">{r.d.product.name}</a><div class="label">{[r.d.product.code,r.d.product.group].filter(Boolean).join(' · ')}</div></td>
     <td><span class={['text-xs font-semibold',r.urgency==='now'?'text-destructive':'']}>{r.urgency==='now'?'Now':'Soon'}</span><div class="label">{lasts(r.d.cover)} left</div></td>
     <td class="num">{grams(r.d.stock)}</td><td class="num">{r.committed?grams(r.committed):'—'}</td><td class="num">{grams(Math.round(r.d.perDay))}</td><td class="num">{grams(Math.round(r.point))}</td><td class="num font-semibold">{grams(r.qty)}</td>
     <td class="pr-4">{#if r.supplier}{#if r.supplier.id}<a href={`/customers/${r.supplier.id}`} class="hover:underline">{r.supplier.name}</a>{:else}{r.supplier.name}{/if}<div class="label">{dateLabel(r.supplier.date)}</div>{:else}<span class="label">—</span>{/if}</td></tr>
    {:else}<tr><td colspan="8">{@render empty('Nothing to buy: stock covers the coming weeks at the present pace.')}</td></tr>{/each}
   </tbody></table></div>
   {@render more('order',toOrder.length)}
  </section>
  {#if over.length}<section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(PackageSearch,'Overstocked','More than six months of stock at the present pace: money held in metal. Show these first, or hold back on buying.')}</div>
   <ul>{#each cap('over',over) as r (r.d.product.id)}<li class="border-b last:border-0"><a href={`/products/${r.d.product.id}`} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.d.product.name}</span><span class="label">{grams(r.d.stock)} in stock</span></span><span class="num text-xs">{lasts(r.d.cover)}</span></a></li>{/each}</ul>
   {@render more('over',over.length)}
  </section>{/if}

 {:else if tab==='anomalies'}
  <div class="flex flex-wrap items-center justify-between gap-3">
   <div class="flex flex-wrap gap-1.5">
    <button type="button" class={['rounded-full border px-3 py-1 text-sm',!kind?'bg-black text-white':'hover:bg-muted']} onclick={()=>kind=''}>All {open_.length}</button>
    {#each kinds as [k,label] (k)}<button type="button" class={['rounded-full border px-3 py-1 text-sm',kind===k?'bg-black text-white':'hover:bg-muted']} onclick={()=>kind=k}>{label} {open_.filter(a=>a.kind===k).length}</button>{/each}
   </div>
   <label class="label flex items-center gap-2"><input type="checkbox" bind:checked={showReviewed}/>Show checked ({found.length-open_.length})</label>
  </div>
  {#if !admin}<p class="label flex items-start gap-2"><Info class="mt-0.5 size-4 shrink-0"/>Stock adjustments and deleted bills come from the activity log, which only owners and administrators see.</p>{/if}
  <section class="min-w-0 rounded-lg border">
   <ul>{#each cap('found',listed) as a (a.id)}{@const done=reviewed.includes(a.id)}<li class={['grid gap-1 border-b px-4 py-3 last:border-0 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center sm:gap-4',done&&'opacity-60']}>
    <div class="min-w-0"><div class="flex flex-wrap items-center gap-x-3 gap-y-1">{@render level(a.level)}<span class="label">{kinds.find(k=>k[0]===a.kind)?.[1]} · {a.date?dateLabel(a.date):''}</span></div>
     <div class="font-medium break-words">{#if a.href}<a href={a.href} class="hover:underline">{a.title}</a>{:else}{a.title}{/if}</div><p class="label break-words">{a.detail}</p></div>
    <div class="flex gap-2">{#if a.href}<Button variant="outline" size="sm" href={a.href}>Open</Button>{/if}<Button variant="ghost" size="sm" onclick={()=>review(a,!done)}>{done?'Undo':'Checked'}</Button></div>
   </li>{:else}<li>{@render empty(found.length?'Everything here has been checked.':'Nothing unusual found in these bills.')}</li>{/each}</ul>
   {@render more('found',listed.length)}
  </section>

 {:else if tab==='customers'}
  <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
   {@render tile('Buyers',people.list.length.toLocaleString('en-IN'),'Customers and retail buyers by phone')}
   {@render tile('Come back',pct(people.repeatRate),'Bought on two days or more')}
   {@render tile('Usual gap',people.medianGap!==null?`${Math.round(people.medianGap)} days`:'—','Between visits, for those who return')}
   {@render tile('Gone quiet',String(atRisk.length),'Regulars who have not bought lately')}
  </div>
  {#if due.length}<section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Repeat,'Due to buy again','From each customer\'s usual gap between visits: overdue first, then the next two weeks.')}</div>
   <ul>{#each cap('due',due) as c (c.key)}<li class="flex flex-wrap items-center gap-3 border-b px-4 py-2.5 last:border-0">
    <span class="min-w-0 flex-1">{#if c.href}<a href={c.href} class="block truncate font-medium hover:underline">{c.name}</a>{:else}<span class="block truncate font-medium">{c.name}</span>{/if}<span class="label block truncate">Every {Math.round(c.gap??0)} days · last {dateLabel(c.last)}{c.groups.length?` · ${c.groups.join(', ')}`:''}</span></span>
    <span class={['text-sm',c.due==='overdue'&&'font-semibold']}>{c.due==='overdue'?'Overdue':`Around ${dateLabel(c.nextDate??'')}`}</span>
    {#if c.phone}<span class="flex gap-1"><Button variant="ghost" size="icon" href={tel(c.phone)} aria-label={`Phone ${c.name}`} title="Phone"><Phone/></Button><Button variant="ghost" size="icon" href={wa(c.phone)} target="_blank" rel="noopener noreferrer" aria-label={`WhatsApp ${c.name}`} title="WhatsApp"><MessageCircle/></Button></span>{/if}
   </li>{/each}</ul>
   {@render more('due',due.length)}
  </section>{/if}
  <section class="min-w-0 rounded-lg border">
   <div class="flex flex-wrap items-start justify-between gap-3 border-b px-4 py-3">{@render head(Users,'Customer segments','By how lately, how often and how much each bought (the last 12 months), scored in fifths.')}<Input class="w-full sm:w-56" placeholder="Search name or phone" aria-label="Search customers" bind:value={who}/></div>
   <div class="no-scrollbar flex gap-1.5 overflow-x-auto border-b px-4 py-2.5">
    <button type="button" class={['shrink-0 rounded-full border px-3 py-1 text-sm',!segment?'bg-black text-white':'hover:bg-muted']} onclick={()=>segment=''}>All {people.list.length}</button>
    {#each Object.entries(segments) as [s,info] (s)}{#if people.count[s as Segment]}<button type="button" class={['shrink-0 rounded-full border px-3 py-1 text-sm',segment===s?'bg-black text-white':'hover:bg-muted']} title={info.about} onclick={()=>segment=s as Segment}>{info.label} {people.count[s as Segment]}</button>{/if}{/each}
   </div>
   {#if segment}<p class="label border-b px-4 py-2">{segments[segment].about}. <b class="text-foreground">Next step:</b> {segments[segment].act}.</p>{/if}
   <div class="overflow-x-auto"><table class="data-table w-full"><thead><tr><th class="pl-4">Customer</th><th>Segment</th><th>Last bought</th><th class="num">Visits</th><th class="num">Average bill</th><th class="num">Drift risk</th><th class="num">Next 12 months</th><th class="pr-4">Likes</th></tr></thead><tbody>
    {#each cap('customers',customers) as c (c.key)}<tr><td class="pl-4">{#if c.href}<a href={c.href} class="font-medium hover:underline">{c.name}</a>{:else}<span class="font-medium">{c.name}</span>{/if}<div class="label">{c.phone}{c.href?'':c.phone?' · retail':'Retail'}</div></td>
     <td><span class="text-sm font-medium">{segments[c.segment].label}</span><div class="label">R{c.r} F{c.f} M{c.m}</div></td><td>{ago(c.recency)}<div class="label">{c.weekday?`Often on ${c.weekday}s`:''}</div></td><td class="num">{c.visits}</td><td class="num">{money(Math.round(c.avgBill))}</td>
     <td class={['num',c.churn>=0.6&&'font-semibold']}>{pct(c.churn)}</td><td class="num">{money(Math.round(c.value12))}</td><td class="pr-4">{c.groups.join(', ')||'—'}</td></tr>
    {:else}<tr><td colspan="8">{@render empty('No customer matches.')}</td></tr>{/each}
   </tbody></table></div>
   {@render more('customers',customers.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Sparkles,'Bought together','Product groups on the same bill more often than chance: suggest the second to whoever buys the first.')}</div>
   <ul>{#each people.pairs as p (p.a+p.b)}<li class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0"><span class="min-w-0"><span class="font-medium">{p.a}</span> <span class="label">with</span> <span class="font-medium">{p.b}</span></span><span class="label text-right tabular-nums">{p.bills} bills · {p.lift.toFixed(1)}× chance · {pct(p.confidence)} of the time</span></li>
   {:else}<li>{@render empty(people.baskets<20?'Needs more bills with several product groups.':'No two groups sell together more than chance.')}</li>{/each}</ul>
  </section>
 {/if}
</div>
