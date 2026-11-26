<script lang="ts">
 import { Clock, Coins, FileDown, Hammer, PackageX, TrendingUp, Trophy, Users, Warehouse } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import PriorityBadge from './PriorityBadge.svelte';
 import { money, grams, docFine, lowList, stockTotal, isLowRack, rackLimit, settingsOf, isImitation, today, dateLabel, selfCustomer, worksByStep, workBilled, stepFigures, retailMetal, type ERPRecord, type Company, type Metal } from '$lib/types';
 // Sales statistics for the metal the app works in, from the bills the app holds. Settled bills are in no list, so they do not count.
 let {records, company, metal}:{records:ERPRecord[];company:Company;metal:Metal}=$props();
 type Measure='amount'|'weight';
 type Row={id:string;name:string;sub:string;href:string;weight:number;amount:number;docs:Set<string>};
 const periods=[['30','30 days'],['90','90 days'],['365','12 months'],['all','All time']] as const;
 const measures=[['amount','Amount'],['weight','Weight']] as const;
 let period=$state<string>('90');let measure=$state<Measure>('amount');let hover=$state(-1);
 // Each list shows its first 5; Show all opens the rest in place.
 const few=5;
 let all=$state<Record<string,boolean>>({});
 const cap=<T,>(key:string,list:T[])=>all[key]?list:list.slice(0,few);
 const shift=(date:string,days:number)=>{const d=new Date(date+'T00:00:00Z');d.setUTCDate(d.getUTCDate()+days);return d.toISOString().slice(0,10)};
 const addMonths=(ym:string,n:number)=>{const [y,m]=ym.split('-').map(Number);return new Date(Date.UTC(y,m-1+n,1)).toISOString().slice(0,7)};
 const day=today(),thisMonth=day.slice(0,7);
 // Sales and retail bills count up and sales returns down; drafts moved nothing, so they do not count.
 const sign:Record<string,number>={sales:1,retail:1,sales_return:-1};
 const s=(x:ERPRecord)=>sign[x.type||'sales']??0;
 let bills=$derived(records.filter(x=>(x.kind==='invoices'||x.kind==='retail')&&x.status!=='draft'&&s(x)));
 let products=$derived(records.filter(x=>x.kind==='products'));
 let byId=$derived(new Map(records.map(x=>[x.id,x])));
 const weightOf=(x:ERPRecord)=>x.lines.reduce((t,l)=>t+l.netWeightMg,0);
 const valueOf=(x:ERPRecord,m:Measure)=>s(x)*(m==='amount'?x.amountPaise:weightOf(x));
 let from=$derived(period==='all'?'':shift(day,1-Number(period)));
 let inPeriod=$derived(bills.filter(x=>x.date>=from));
 let sold=$derived(inPeriod.filter(x=>s(x)>0));
 let tiles=$derived([
  {label:`${metal} sales`,value:money(inPeriod.reduce((t,x)=>t+valueOf(x,'amount'),0)),sub:`${sold.length} bill${sold.length===1?'':'s'}, less returns`},
  {label:'Weight sold',value:grams(inPeriod.reduce((t,x)=>t+valueOf(x,'weight'),0)),sub:'Net weight, after bags'},
  // An imitation metal has no fine; its pieces sold show instead.
  isImitation(settingsOf(company),metal)?{label:'Pieces sold',value:inPeriod.reduce((t,x)=>t+s(x)*x.lines.reduce((p,l)=>p+l.pieces,0),0).toLocaleString('en-IN'),sub:'Less returns'}
  :{label:`Fine ${metal.toLowerCase()} sold`,value:grams(inPeriod.reduce((t,x)=>t+s(x)*docFine(x),0)),sub:'With touch and wastage'},
  {label:'Average bill',value:money(sold.length?Math.round(sold.reduce((t,x)=>t+x.amountPaise,0)/sold.length):0),sub:`${new Set(sold.map(x=>x.customerId)).size} customers bought`},
 ]);

 // The chart: 12 full months, this month so far, and 3 months ahead.
 const months=Array.from({length:16},(_,i)=>addMonths(thisMonth,i-12));
 // Least squares through the points, as a function of the month's place.
 function trend(ys:number[]){const n=ys.length,mx=(n-1)/2,my=ys.reduce((a,b)=>a+b,0)/n;let num=0,den=0;ys.forEach((y,x)=>{num+=(x-mx)*(y-my);den+=(x-mx)**2});const b=den?num/den:0;return (x:number)=>my+b*(x-mx)}
 let monthly=$derived.by(()=>{const sums=new Map<string,number>();for(const x of bills){const k=x.date.slice(0,7);sums.set(k,(sums.get(k)??0)+valueOf(x,measure))}
  // ponytail: a straight line through the full months since the first sale, blind to festival and wedding seasons; compare with the same month last year once two years of bills exist.
  const full=months.slice(0,12).map(m=>sums.get(m)??0),start=full.findIndex(v=>v!==0),fit=start>=0&&12-start>=3?trend(full.slice(start)):null;
  return months.map((month,i)=>({month,actual:month<=thisMonth?sums.get(month)??0:undefined,forecast:fit&&i>=12?Math.max(0,Math.round(fit(i-start))):undefined}))});
 let next=$derived(monthly[13]);
 const nice=(v:number)=>{const p=10**Math.floor(Math.log10(v));return [1,2,2.5,5,10].map(k=>k*p).find(k=>k>=v)!};
 let top=$derived(nice(Math.max(1,...monthly.map(m=>Math.max(m.actual??0,m.forecast??0)))));
 const pct=(v=0)=>`${Math.max(0,v)/top*100}%`;
 const show=(v:number)=>measure==='amount'?money(v):grams(v);
 const axis=(v:number)=>measure==='amount'?new Intl.NumberFormat('en-IN',{style:'currency',currency:'INR',notation:'compact',maximumFractionDigits:1}).format(v/100):`${Math.round(v/1000).toLocaleString('en-IN')} g`;
 const monthName=(ym:string,year=false)=>new Intl.DateTimeFormat('en-IN',{month:'short',...(year?{year:'numeric'}:{}),timeZone:'UTC'}).format(new Date(ym+'-01T00:00:00Z'));

 // Best sellers and best customers in the period, by the chosen measure. parts says whom a bill counts for, and how much.
 type Who=Pick<Row,'id'|'name'|'sub'|'href'>;
 function ranked(parts:(x:ERPRecord)=>{who:Who;weight:number;amount:number}[]){const rows=new Map<string,Row>();
  for(const x of inPeriod)for(const {who,weight,amount} of parts(x)){const r=rows.get(who.id)??{...who,weight:0,amount:0,docs:new Set<string>()};r.weight+=s(x)*weight;r.amount+=s(x)*amount;r.docs.add(x.id);rows.set(who.id,r)}
  return [...rows.values()].sort((a,b)=>b[measure]-a[measure])}
 const productOf=(id:string,name:string):Who=>{const p=byId.get(id);return {id,name:p?.name||name,sub:p?.code||'',href:p?`/products/${id}`:''}};
 const customerOf=(x:ERPRecord):Who=>{const c=byId.get(x.customerId);return {id:x.customerId,name:c?.name||x.customerName,sub:[c?.code,c?.phones[0]].filter(Boolean).join(' · '),href:`/customers/${x.customerId}`}};
 let topProducts=$derived(ranked(x=>x.lines.filter(l=>l.productId).map(l=>({who:productOf(l.productId,l.description),weight:l.netWeightMg,amount:l.amountPaise}))));
 let topCustomers=$derived(ranked(x=>x.customerId?[{who:customerOf(x),weight:weightOf(x),amount:x.amountPaise}]:[]));
 let byGroup=$derived.by(()=>{const sums=new Map<string,number>();for(const x of inPeriod)for(const l of x.lines){const g=byId.get(l.productId)?.group||'No group';sums.set(g,(sums.get(g)??0)+s(x)*(measure==='amount'?l.amountPaise:l.netWeightMg))}return [...sums].filter(([,v])=>v>0).sort((a,b)=>b[1]-a[1])});

 // Stock forecast: each product's daily sale over the last 90 days, and how long its stock lasts at that pace.
 let pace=$derived.by(()=>{const since=shift(day,-89),out=new Map<string,number>();for(const x of bills)if(x.date>=since)for(const l of x.lines)out.set(l.productId,(out.get(l.productId)??0)+s(x)*l.netWeightMg);
  return products.map(p=>{const perDay=Math.max(0,out.get(p.id)??0)/90,stock=stockTotal(p);return {p,perDay,stock,days:perDay?stock/perDay:Infinity,need:Math.max(0,Math.round(perDay*30-stock))}})});
 let runningOut=$derived(pace.filter(x=>x.perDay>0).sort((a,b)=>a.days-b.days));
 let slow=$derived(pace.filter(x=>x.stock>0&&!x.perDay).sort((a,b)=>b.stock-a.stock));
 const lasts=(days:number,stock:number)=>stock<=0?'Out of stock':days<1?'Under a day':`${Math.floor(days)} day${Math.floor(days)===1?'':'s'}`;
 let low=$derived(lowList(company,records,metal));
 let settings=$derived(settingsOf(company));
 let lowRacks=$derived(records.filter(r=>isLowRack(r,settings)).sort((a,b)=>a.weightMg-b.weightMg));
 // Profit this financial year (1 April to 31 March), from the bills above (sales and retail, less sales returns). The fine and the rupees
 // count apart: a line's wastage profit counts once both wastages are known, its rate profit once both rates are known, and a part whose
 // figures are missing is left out (never guessed, no defaults). Sale wastage: the product's, else the wastage the bill charged.
 // A sales bill's line (not on a metal without touch, nor a rupee line): fine = net × (sale wastage − purchase wastage); amount = net ×
 // (sale rate − purchase rate a gram). A retail line, all in rupees: the metal's margin, what it sold for less what it cost at the
 // purchase wastage (net × fine rate × (wastage − purchase wastage)), and the making's margin, the rest of what it sold for (less its
 // share of the discount) less the purchase rate a gram (a piece on lines sold by the piece). Products with a part left out are named
 // apart, to fill in. Works: what customers pay for the works on their process steps this year less those works (see workProfits);
 // the company's own steps (Self) are a cost of its stock.
 const fyStart=(()=>{const [y,m]=day.split('-').map(Number);return `${m>=4?y:y-1}-04-01`})();
 const fyLabel=`FY ${fyStart.slice(0,4)}–${String(Number(fyStart.slice(0,4))+1).slice(2)}`;
 let imit=$derived(isImitation(settings,metal));
 type Profit={id:string;name:string;sub:string;href:string;net:number;fine:number;amount:number;retail:number};
 let profitBook=$derived.by(()=>{const rows=new Map<string,Profit>(),noWastage=new Map<string,Who>(),noRate=new Map<string,Who>();
  for(const x of bills)if(x.date>=fyStart)for(const l of x.lines){if(!l.productId)continue;const p=byId.get(l.productId);if(!p)continue;const retail=x.kind==='retail'||x.type==='retail';
   const who=productOf(l.productId,l.description),sign=s(x),net=sign*l.netWeightMg;
   // A line carries metal when it is priced by weight or piece on a sales bill, or by the gram's fine rate on a retail bill.
   const metalLine=!imit&&(retail?l.rateType==='retail'&&l.retailUnit!=='fixed':l.rateType!=='qty');
   const saleW=p.saleWastageBps||l.wastageBps,buyW=p.purchaseWastageBps,wastage=metalLine&&saleW>0&&buyW>0;
   const rate=retail?p.purchaseRatePaise>0:p.saleRatePaise>0&&p.purchaseRatePaise>0;
   if(metalLine&&!wastage)noWastage.set(who.id,who);
   if(!rate)noRate.set(who.id,who);
   if(!wastage&&!rate)continue;
   const r=rows.get(l.productId)??{...who,net:0,fine:0,amount:0,retail:0};r.net+=net;
   if(retail){const metalSold=retailMetal(l);
    if(wastage)r.retail+=sign*Math.round(l.netWeightMg*(l.fineRatePaise??0)*(l.wastageBps-buyW)/10000/1000);
    if(rate){const making=l.amountPaise-(l.discountPaise??0)-metalSold,cost=l.rateType==='piece'||l.retailUnit==='pc'||l.retailUnit==='fixed'?l.pieces*p.purchaseRatePaise:Math.round(l.netWeightMg*p.purchaseRatePaise/1000);r.retail+=sign*(making-cost)}}
   else{if(wastage)r.fine+=Math.round(net*(saleW-buyW)/10000);if(rate)r.amount+=Math.round(net*(p.saleRatePaise-p.purchaseRatePaise)/1000)}
   rows.set(l.productId,r)}
  return {rows:[...rows.values()].sort((a,b)=>(b.amount+b.retail)-(a.amount+a.retail)||b.fine-a.fine),noWastage:[...noWastage.values()],noRate:[...noRate.values()]}});
 let profits=$derived(profitBook.rows);
 // Works profit is actual, from the works linked to customers' steps dated this year: what the customer pays for each (its share of the
 // step, see workBilled) less the work's amount. A step on no template with no works counts its price and employee rate once it finished.
 type WorkProfit={name:string;steps:number;works:number;earned:number;cost:number;profit:number};
 let workProfits=$derived.by(()=>{const rows=new Map<string,WorkProfit>(),by=worksByStep(records);
  for(const p of products)for(const step of p.processes??[]){if(!step.customerId||step.customerId===selfCustomer)continue;
   const all=by.get(step.id)??[],now=all.filter(w=>w.date>=fyStart);let earned=0,cost=0;
   if(all.length){for(const w of now){earned+=workBilled(company,step,w,all);cost+=w.amountPaise}}
   else if(step.status==='done'&&(step.completedAt??'').slice(0,10)>=fyStart){const f=stepFigures(company,step);earned=f.billedPaise;cost=f.costPaise}
   if(!now.length&&!earned&&!cost)continue;
   const r=rows.get(step.name)??{name:step.name,steps:0,works:0,earned:0,cost:0,profit:0};r.steps++;r.works+=now.length;r.earned+=earned;r.cost+=cost;r.profit+=earned-cost;rows.set(step.name,r)}
  return [...rows.values()].sort((a,b)=>b.profit-a.profit)});
 const sum=<T,>(list:T[],key:(x:T)=>number)=>list.reduce((t,x)=>t+key(x),0);
 let profitTiles=$derived([
  ...(imit?[]:[{label:`Fine ${metal.toLowerCase()} profit`,value:grams(sum(profits,x=>x.fine)),sub:'Sales bills: sale wastage − purchase wastage'}]),
  {label:'Amount profit',value:money(sum(profits,x=>x.amount)),sub:'Sales bills: sale rate − purchase rate'},
  {label:'Retail profit',value:money(sum(profits,x=>x.retail)),sub:imit?'Retail bills: making less purchase rate':'Retail bills: wastage and making margins'},
  {label:'Works profit',value:money(sum(workProfits,x=>x.profit)),sub:`${sum(workProfits,x=>x.works)} work${sum(workProfits,x=>x.works)===1?'':'s'} on customers' processes`},
  {label:'In rupees, all',value:money(sum(profits,x=>x.amount+x.retail)+sum(workProfits,x=>x.profit)),sub:imit?'Amount, retail and works':'Amount, retail and works, besides the fine'},
 ]);
 async function lowPDF(){try{const {exportLowStockPDF}=await import('$lib/pdf');await exportLowStockPDF(company,records,metal)}catch(e){toast.error((e as Error).message)}}
</script>

{#snippet toggle(label:string,options:readonly (readonly [string,string])[],value:string,pick:(v:string)=>void)}
 <div class="flex rounded-lg border p-0.5" role="radiogroup" aria-label={label}>{#each options as [v,text] (v)}<button type="button" role="radio" aria-checked={value===v} class={['rounded-md px-2.5 py-1 text-sm font-medium',value===v?'bg-black text-white':'text-muted-foreground hover:bg-muted hover:text-black']} onclick={()=>pick(v)}>{text}</button>{/each}</div>
{/snippet}
{#snippet head(Icon:typeof Users,title:string,note:string)}<div class="flex items-start gap-2.5"><Icon class="mt-0.5 size-4 shrink-0"/><div><h2 class="font-semibold">{title}</h2><p class="label">{note}</p></div></div>{/snippet}
{#snippet missing(title:string,list:Who[])}<p class="border-b bg-amber-50 px-4 py-2 text-sm text-amber-900">{title}: {#each list.slice(0,12) as m,i (m.id)}{i?', ':''}{#if m.href}<a href={`${m.href}/edit`} class="underline">{m.name}</a>{:else}{m.name}{/if}{/each}{list.length>12?` and ${list.length-12} more`:''}.</p>{/snippet}
{#snippet more(key:string,total:number)}{#if total>few}<button type="button" class="label w-full border-t px-4 py-2 text-center hover:bg-muted hover:text-black" onclick={()=>all[key]=!all[key]}>{all[key]?'Show fewer':`Show all ${total}`}</button>{/if}{/snippet}
{#snippet ranking(key:string,list:Row[],empty:string)}{@const rows=cap(key,list)}{@const max=Math.max(1,...rows.map(r=>r[measure]))}
 <ol>{#each rows as r,i (r.id)}<li class="grid grid-cols-[1.25rem_minmax(0,1fr)_auto] items-center gap-x-3 border-b px-4 py-2.5 last:border-0">
  <span class="label tabular-nums">{i+1}</span>
  <span class="min-w-0">{#if r.href}<a href={r.href} class="block truncate font-medium hover:underline">{r.name}</a>{:else}<span class="block truncate font-medium">{r.name}</span>{/if}{#if r.sub}<span class="label block truncate">{r.sub}</span>{/if}
   <span class="mt-1.5 block h-1.5 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${Math.max(0,r[measure])/max*100}%`}></span></span></span>
  <span class="text-right"><span class="block font-medium tabular-nums">{show(r[measure])}</span><span class="label block tabular-nums">{measure==='amount'?grams(r.weight):money(r.amount)} · {r.docs.size} bill{r.docs.size===1?'':'s'}</span></span>
 </li>{:else}<li class="label px-4 py-3">{empty}</li>{/each}</ol>
 {@render more(key,list.length)}
{/snippet}

<div class="grid gap-6">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <p class="label">{metal} sales from issued sales and retail bills, less sales returns. Amounts include tax unless a list says otherwise.</p>
  <div class="flex flex-wrap gap-2">{@render toggle('Period',periods,period,v=>period=v)}{@render toggle('Measure',measures,measure,v=>measure=v as Measure)}</div>
 </div>

 <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
  {#each tiles as t (t.label)}<div class="rounded-lg border p-4"><div class="label">{t.label}</div><div class="mt-1 text-2xl font-semibold tabular-nums">{t.value}</div><div class="label mt-1">{t.sub}</div></div>{/each}
 </div>

 <section class="min-w-0 rounded-lg border">
  <div class="border-b px-4 py-3">{@render head(Coins,`Profit · ${fyLabel}`,`This financial year, from ${dateLabel(fyStart)}, less returns.${imit?'':' Wastage profit counts where the product has both wastages, '}${imit?' Rate profit counts':'rate profit'} where it has both rates (sales bills) or its purchase rate (retail bills); a part without them is not counted.`)}</div>
  {#if !imit&&profitBook.noWastage.length}{@render missing('Wastage profit not counted, no purchase or sale wastage',profitBook.noWastage)}{/if}
  {#if profitBook.noRate.length}{@render missing('Rate profit not counted, no purchase or sale rate',profitBook.noRate)}{/if}
  <div class="grid gap-4 p-4 sm:grid-cols-2 lg:grid-cols-5">
   {#each profitTiles as t (t.label)}<div class="rounded-lg border p-4"><div class="label">{t.label}</div><div class={['mt-1 text-2xl font-semibold tabular-nums',t.value.startsWith('-')||t.value.startsWith('−')?'text-destructive':'']}>{t.value}</div><div class="label mt-1">{t.sub}</div></div>{/each}
  </div>
  <div class="grid gap-6 border-t p-4 lg:grid-cols-2">
   <div class="min-w-0"><h3 class="mb-2 font-medium">By product</h3>
    <div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>Product</th><th class="num">Net sold</th>{#if !imit}<th class="num">Fine profit</th>{/if}<th class="num">Amount profit</th><th class="num">Retail profit</th></tr></thead><tbody>
     {#each cap('profit',profits) as r (r.id)}<tr><td>{#if r.href}<a href={r.href} class="font-medium hover:underline">{r.name}</a>{:else}<span class="font-medium">{r.name}</span>{/if}<div class="label">{r.sub}</div></td><td class="num">{grams(r.net)}</td>{#if !imit}<td class="num">{grams(r.fine)}</td>{/if}<td class="num">{money(r.amount)}</td><td class="num">{money(r.retail)}</td></tr>
     {:else}<tr><td colspan="5" class="label">No sales of products with their {imit?'rates':'wastages or rates'} this financial year.</td></tr>{/each}
    </tbody></table></div>{@render more('profit',profits.length)}
   </div>
   <div class="min-w-0"><h3 class="mb-2 flex items-center gap-1.5 font-medium"><Hammer class="size-4"/>Works, by process</h3>
    <div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>Process</th><th class="num">Steps</th><th class="num">Works</th><th class="num">Customers pay</th><th class="num">Works cost</th><th class="num">Profit</th></tr></thead><tbody>
     {#each cap('works',workProfits) as r (r.name)}<tr><td class="font-medium">{r.name}</td><td class="num">{r.steps}</td><td class="num">{r.works}</td><td class="num">{money(r.earned)}</td><td class="num">{money(r.cost)}</td><td class="num">{money(r.profit)}</td></tr>
     {:else}<tr><td colspan="6" class="label">No work on a customer's process this financial year.</td></tr>{/each}
    </tbody></table></div>{@render more('works',workProfits.length)}
   </div>
  </div>
 </section>

 <section class="min-w-0 rounded-lg border">
  <div class="flex flex-wrap items-start justify-between gap-3 border-b px-4 py-3">
   {@render head(TrendingUp,'Monthly sales and forecast','The last 12 months, this month so far, and the next 3 months on the trend of the full months.')}
   {#if next.forecast!==undefined}<div class="text-right"><div class="label">Expected in {monthName(next.month,true)}</div><div class="text-xl font-semibold tabular-nums">{show(next.forecast)}</div></div>{/if}
  </div>
  <div class="p-4">
   {#if monthly[12].forecast===undefined}<p class="label mb-3">The forecast starts once there are 3 full months of sales.</p>{/if}
   <div class="relative h-56 pl-14">
    {#each [1,0.5,0] as f (f)}<div class={['absolute right-0 left-14 border-t',f?'border-dashed':'border-foreground/40']} style:bottom={`${f*100}%`}><span class="label absolute top-0 -left-14 w-12 -translate-y-1/2 text-right tabular-nums">{axis(top*f)}</span></div>{/each}
    <div class="absolute inset-y-0 right-0 left-14 flex items-end gap-0.5" role="presentation" onmouseleave={()=>hover=-1}>
     {#each monthly as m,i (m.month)}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="relative flex h-full min-w-0 flex-1 items-end justify-center" role="img" aria-label={`${monthName(m.month,true)}: ${m.actual!==undefined?`sales ${show(m.actual)}`:''}${m.forecast!==undefined?` forecast ${show(m.forecast)}`:''}`} onmouseenter={()=>hover=i}>
       {#if hover===i}<div class="absolute inset-0 rounded-md bg-muted"></div>{/if}
       {#if m.forecast!==undefined}<div class="absolute bottom-0 w-3/5 max-w-8 rounded-t-[4px] border border-b-0 border-dashed border-muted-foreground bg-[repeating-linear-gradient(135deg,var(--input)_0_2px,transparent_2px_6px)]" style:height={pct(m.forecast)}></div>{/if}
       {#if m.actual}<div class="relative w-3/5 max-w-8 rounded-t-[4px] bg-black" style:height={pct(m.actual)}></div>{/if}
      </div>
     {/each}
    </div>
    {#if hover>=0}{@const m=monthly[hover]}<div class="pointer-events-none absolute top-0 z-10 grid min-w-40 gap-0.5 rounded-md border bg-white px-3 py-2 text-xs shadow-md" style:left={`calc(3.5rem + (100% - 3.5rem) * ${(hover+0.5)/monthly.length})`} style:transform={`translateX(${hover<3?'0':hover>monthly.length-4?'-100%':'-50%'})`}>
     <div class="font-medium">{monthName(m.month,true)}{m.month===thisMonth?' · so far':''}</div>
     {#if m.actual!==undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Sales</span><span class="tabular-nums">{show(m.actual)}</span></div>{/if}
     {#if m.forecast!==undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Forecast</span><span class="tabular-nums">{show(m.forecast)}</span></div>{/if}
    </div>{/if}
   </div>
   <div class="mt-2 flex gap-0.5 pl-14">{#each monthly as m,i (m.month)}<span class={['label min-w-0 flex-1 truncate text-center',i%2&&'max-sm:invisible',m.month===thisMonth&&'font-semibold text-foreground']}>{monthName(m.month)}</span>{/each}</div>
   <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
    <span class="label inline-flex items-center gap-1.5"><span class="size-3 rounded-[3px] bg-black"></span>Sales</span>
    <span class="label inline-flex items-center gap-1.5"><span class="size-3 rounded-[3px] border border-dashed border-muted-foreground bg-[repeating-linear-gradient(135deg,var(--input)_0_2px,transparent_2px_6px)]"></span>Forecast</span>
    <details class="ml-auto max-w-full open:basis-full"><summary class="label cursor-pointer hover:text-black">Show as a table</summary>
     <div class="overflow-x-auto"><table class="data-table mt-2 w-full"><thead><tr><th>Month</th><th class="num">Sales</th><th class="num">Forecast</th></tr></thead><tbody>{#each monthly as m (m.month)}<tr><td>{monthName(m.month,true)}</td><td class="num">{m.actual!==undefined?show(m.actual):'—'}</td><td class="num">{m.forecast!==undefined?show(m.forecast):'—'}</td></tr>{/each}</tbody></table></div>
    </details>
   </div>
  </div>
 </section>

 <div class="grid gap-6 lg:grid-cols-2">
  <section class="min-w-0 rounded-lg border"><div class="border-b px-4 py-3">{@render head(Trophy,'Top selling products',`Best in the period by ${measure}${measure==='amount'?', before tax':''}.`)}</div>{@render ranking('products',topProducts,'No sales in this period.')}</section>
  <section class="min-w-0 rounded-lg border"><div class="border-b px-4 py-3">{@render head(Users,'Top customers',`Biggest buyers in the period by ${measure}.`)}</div>{@render ranking('customers',topCustomers,'No sales in this period.')}</section>
 </div>

 <div class="grid gap-6 lg:grid-cols-2">
  <section class="min-w-0 rounded-lg border"><div class="border-b px-4 py-3">{@render head(Clock,'Stock running out','At the pace of the last 90 days of sales. To order covers the next 30 days.')}</div>
   <div class="overflow-x-auto"><table class="data-table w-full"><thead><tr><th class="pl-4">Product</th><th class="num">Sells a day</th><th class="num">Stock</th><th class="num">Lasts</th><th class="num pr-4">To order</th></tr></thead><tbody>
    {#each cap('running',runningOut) as x (x.p.id)}<tr><td class="pl-4"><a href={`/products/${x.p.id}`} class="font-medium hover:underline">{x.p.name}</a><div class="label">{x.p.code}</div></td><td class="num">{grams(Math.round(x.perDay))}</td><td class="num">{grams(x.stock)}</td><td class={['num',x.days<15&&'font-semibold']}>{lasts(x.days,x.stock)}</td><td class="num pr-4">{x.need?grams(x.need):'—'}</td></tr>
    {:else}<tr><td colspan="5" class="label pl-4">No product sold in the last 90 days.</td></tr>{/each}
   </tbody></table></div>
   {@render more('running',runningOut.length)}
  </section>
  <section class="min-w-0 rounded-lg border"><div class="border-b px-4 py-3">{@render head(PackageX,'Not selling','In stock, but no sales in the last 90 days. Heaviest first.')}</div>
   <ul>{#each cap('slow',slow) as x (x.p.id)}<li class="border-b last:border-0"><a href={`/products/${x.p.id}`} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{x.p.name}</span><span class="label">{x.p.code}{x.p.group?` · ${x.p.group}`:''}</span></span><span class="num text-xs">{grams(x.stock)}</span></a></li>{:else}<li class="label px-4 py-3">Every product in stock sold in the last 90 days.</li>{/each}</ul>
   {@render more('slow',slow.length)}
  </section>
 </div>

 <div class="grid gap-6 lg:grid-cols-3">
  <section class="min-w-0 rounded-lg border">
   <div class="flex items-start justify-between gap-2 border-b px-4 py-3">{@render head(PackageX,'Low stock','Range groups and products at or below their minimum, the most urgent first.')}<Button variant="ghost" size="sm" disabled={!low.length} onclick={lowPDF}><FileDown data-icon="inline-start"/>PDF</Button></div>
   <ul>{#each cap('low',low) as r (r.key)}<li class="border-b last:border-0"><a href={r.href} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.name}</span><span class="label">{r.label}</span></span><span class="flex shrink-0 flex-col items-end gap-1"><PriorityBadge held={r.held} min={r.min}/><span class="num text-xs">{grams(r.held)} of {grams(r.min)}</span></span></a></li>{:else}<li class="label px-4 py-3">All stock is above its minimum.</li>{/each}</ul>
   {@render more('low',low.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Warehouse,'Low racks','Racks at or below their low weight. Lightest first.')}</div>
   <ul>{#each cap('racks',lowRacks) as r (r.id)}<li class="border-b last:border-0"><a href={`/racks/${r.id}?fill=1`} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.name}</span><span class="label">{r.code}{r.group?` · ${r.group}`:''}</span></span><span class="num text-xs">{grams(r.weightMg)} of {grams(rackLimit(r,settings))}</span></a></li>{:else}<li class="label px-4 py-3">{settings.rackLowMg||records.some(r=>r.kind==='racks'&&r.minStockMg)?'No rack is low.':'Set a low rack weight in Settings, Racks.'}</li>{/each}</ul>
   {@render more('racks',lowRacks.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(TrendingUp,'Sales by product group',`In the period by ${measure}${measure==='amount'?', before tax':''}.`)}</div>
   {#if byGroup.length}{@const max=byGroup[0][1]}<ul class="grid gap-3 p-4">{#each cap('groups',byGroup) as [g,v] (g)}<li class="grid gap-1"><div class="flex justify-between gap-3"><span class="truncate">{g}</span><span class="tabular-nums">{show(v)}</span></div><span class="block h-1.5 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${v/max*100}%`}></span></span></li>{/each}</ul>{@render more('groups',byGroup.length)}
   {:else}<p class="label px-4 py-3">No sales in this period.</p>{/if}
  </section>
 </div>
</div>
