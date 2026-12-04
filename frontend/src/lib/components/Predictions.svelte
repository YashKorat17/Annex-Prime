<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { onMount, untrack } from 'svelte';
 import { Activity, BrainCircuit, CalendarRange, CircleCheck, CircleX, Coins, Database, Gem, RefreshCw, Scale, TrendingUp } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Collapsible from '$lib/components/ui/collapsible';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import LineChart from './LineChart.svelte';
 import { route, go } from '$lib/router.svelte';
 import { loadForecast, type FcGroup, type FcHorizon, type FcSaved, type Forecast, type HorizonKey } from '$lib/forecast';
 import { weekdays } from '$lib/ai';
 import { dateLabel, grams, money, percent } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Predictions: the server (forecast.go) predicts sales and the MCX price by horizon and relates them; this page shows it.
 // It loads when the page opens and again when the books change (live area "intel"); the AI insights page stays as it is.
 let {store}:{store:WorkspaceStore}=$props();
 const tabs=[['sales','Sales',TrendingUp],['profit','Profit',Coins],['price','MCX price',Gem],['relations','Price & sales',Activity],['groups','Purity, wastage, rate',Scale],['patterns','Patterns',CalendarRange],['record','Achievements & errors',CircleCheck]] as const;
 type Tab=(typeof tabs)[number][0];
 let tab=$derived<Tab>((tabs.find(t=>t[0]===route.query.get('tab'))?.[0])??'sales');
 const open=(t:Tab)=>go(`/predictions${t==='sales'?'':`?tab=${t}`}`,true);

 let fc=$state<Forecast|null>(null);let loading=$state(false);let failed=$state('');
 async function load(fresh=false){loading=true;failed='';try{fc=await loadForecast(store.metal,fresh)}catch(e){failed=(e as Error).message}finally{loading=false}}
 onMount(()=>{void load()});
 let seenIntel=untrack(()=>store.changes.intel??0);
 $effect(()=>{const n=store.changes.intel??0;if(n!==seenIntel){seenIntel=n;untrack(()=>void load())}});

 // Sales in rupees or in weight; weight only for a business that sells by weight.
 let measure=$state<'amount'|'weight'>('amount');
 let measures=$derived<[string,string][]>(fc?.sales.weight?[['amount','Amount'],['weight','Weight']]:[['amount','Amount']]);
 let activeMeasure=$derived<'amount'|'weight'>(fc?.sales.weight?measure:'amount');
 let sales=$derived(fc?.sales[activeMeasure]);
 let profitMeasure=$state<'amount'|'fine'>('amount');
 let profitMeasures=$derived<[string,string][]>(fc?.profit?.fine?[['amount','Amount'],['fine','Fine weight']]:[['amount','Amount']]);
 let activeProfitMeasure=$derived<'amount'|'fine'>(fc?.profit?.fine?profitMeasure:'amount');
 let profit=$derived(fc?.profit?.[activeProfitMeasure]);
 let price=$derived(fc?.price);
 let rel=$derived(fc?.relations);
 // Predictions are shown to the whole rupee: paise would claim a precision an estimate does not have.
 const show=(v:number,m:string=activeMeasure)=>(m==='weight'||m==='fine')?grams(Math.round(v)):money(Math.round(v/100)*100);
 // Axis labels stay short: lakh and crore of rupees, grams or kilograms.
 const compact=(paise:number)=>{const r=paise/100,a=Math.abs(r);return a>=1e7?`₹${(r/1e7).toFixed(2)} Cr`:a>=1e5?`₹${(r/1e5).toFixed(2)} L`:`₹${Math.round(r).toLocaleString('en-IN')}`};
 const axisGrams=(v:number)=>Math.abs(v)>=1e6?`${(v/1e6).toFixed(2)} kg`:`${Math.round(v/1000)} g`;
 const axis=(v:number)=>activeMeasure==='weight'?axisGrams(v):compact(v);
 const axisProfit=(v:number)=>activeProfitMeasure==='fine'?axisGrams(v):compact(v);
 const showProfit=(v:number)=>show(v,activeProfitMeasure);
 const axisKg=(p:number)=>`${compact(p)}/kg`;
 const kg=(p:number)=>`${money(Math.round(p/100)*100)}/kg`;
 const pct=(x:number,d=0)=>`${(x*100).toFixed(d)}%`;
 const signed=(x:number,d=1)=>Number.isFinite(x)?`${x>=0?'+':''}${(x*100).toFixed(d)}%`:'—';
 const of=(v:number)=>`${Math.round(v*100)}%`;
 const pValue=(p:number)=>p<0.001?'p < 0.001':`p = ${p.toFixed(3)}`;
 const monthName=(d:string)=>new Date(d.slice(0,10)+'T12:00:00').toLocaleDateString('en-IN',{month:'long',year:'numeric'});
 const shortDay=(d:string)=>new Date(d.slice(0,10)+'T12:00:00').toLocaleDateString('en-IN',{day:'numeric',month:'short'});
 const hourOf=(t:string)=>new Date(t).toLocaleString('en-IN',{day:'numeric',month:'short',hour:'numeric',minute:'2-digit'});
 const horizonName=(h:{key:HorizonKey;from:string},forPrice=false)=>h.key==='day'?(forPrice?'Next session':'Tomorrow'):h.key==='15d'?(forPrice?'In 15 days':'Next 15 days'):h.key==='30d'?(forPrice?'In 30 days':'Next 30 days'):`${monthName(h.from)}${forPrice?' average':''}`;
 const errorWords=(e:number)=>e<0?'Learning: too few past days to test yet':`Backtest error ${pct(e)}`;
 // A horizon tile's lines, built here so the separators keep their spaces.
 const againstLast=(h:FcHorizon,fmt:(v:number)=>string,forPrice:boolean)=>forPrice?`Now ${fmt(h.last)} (${signed(h.value/h.last-1)})`:`The same ${h.key==='day'?'day':'days'} just past: ${fmt(h.last)}${h.last>0?` (${signed(h.value/h.last-1)})`:''}`;
 const track=(h:FcHorizon)=>[errorWords(h.error),h.judged?`${h.hits} of ${h.judged} came true`:'',Math.abs(h.bias-1)>0.005?`corrected ${signed(h.bias-1)}`:''].filter(Boolean).join(' · ');
 const modelNote=(x:{error:number;live?:number})=>[x.error<0?'untested':`off ${pct(x.error)}`,x.live!==undefined?`live ${pct(x.live)}`:''].filter(Boolean).join(' · ');
 const kindLabel=(kind:string,m:string)=>kind==='price'?'MCX price':kind==='profit'?(m==='fine'?'Real profit (fine)':'Real profit'):m==='weight'?'Weight sold':'Sales';
 const valueOf=(kind:string,m:string,v:number)=>kind==='price'?kg(v):show(v,m);
 const savedName=(s:FcSaved)=>`${kindLabel(s.kind,s.measure)} · ${horizonName({key:s.horizon,from:s.from},s.kind==='price')}`;

 let salesPoints=$derived(sales?.ready?[...sales.history.map(d=>({x:d.day,y:d.actual})),...sales.days.map(d=>({x:d.day,y:d.value,low:d.low,high:d.high,future:true}))]:[]);
 let profitPoints=$derived(profit?.ready?[...profit.history.map(d=>({x:d.day,y:d.actual})),...profit.days.map(d=>({x:d.day,y:d.value,low:d.low,high:d.high,future:true}))]:[]);
 let pricePoints=$derived(price?[...price.past.slice(-120).map(p=>({x:p.at,y:p.p})),...price.days.map(d=>({x:d.day,y:d.value,low:d.low,high:d.high,future:true}))]:[]);
 let hourPoints=$derived((price?.hours??[]).map(p=>({x:p.at,y:p.p})));
 let dayTop=$derived(Math.max(1,...(fc?.patterns.weekday??[])));
 let partTop=$derived(Math.max(1,...(fc?.patterns.monthPart??[])));
 let bandTop=$derived(Math.max(1,...(rel?.bands??[]).map(b=>b.weight)));

 // What the relations say, in words.
 let said=$derived.by(()=>{const r=rel;const out:string[]=[];if(!r?.ready)return out;const m=store.metal.toLowerCase();
  if(r.weeks>=12){const e=r.elasticity,a=r.amountElasticity;out.push(`Over ${r.weeks} weeks, when ${m} is 1% dearer you sell about ${Math.abs(e).toFixed(2)}% ${e<0?'less':'more'} weight and ${Math.abs(a).toFixed(2)}% ${a<0?'less':'more'} in rupees, the trend of your business taken out${r.elasticityP<0.1?` (${pValue(r.elasticityP)})`:'; not yet a sure pattern'}.`)}
  const f=r.moves.find(x=>x.key==='falling'),u=r.moves.find(x=>x.key==='rising');
  if(f?.days&&u?.days)out.push(`On days MCX falls you sell ${of(f.index)} of a usual day's weight; on days it rises, ${of(u.index)}.`);
  const best=r.bands.length?r.bands.reduce((a,b)=>b.index>a.index?b:a):undefined;
  if(best)out.push(`The most weight a day sells with MCX between ${kg(best.from)} and ${kg(best.to)}: ${of(best.index)} of your usual day.`);
  const strong=r.lags.filter(l=>l.n>=30&&l.p<0.05).sort((a,b)=>Math.abs(b.corr)-Math.abs(a.corr))[0];
  if(strong)out.push(`Sales follow the price's move over the ${strong.days} day${strong.days===1?'':'s'} before most closely (r = ${strong.corr.toFixed(2)}): ${strong.corr<0?'a rise holds buyers back, a fall brings them in':'buyers come in as the price climbs'}.`);
  const highs=r.purity.filter(g=>g.lean==='high'),lows=r.purity.filter(g=>g.lean==='low');
  if(highs.length)out.push(`When the price is high, buyers lean to ${highs.map(g=>percent(g.from)).join(', ')} touch.`);
  if(lows.length)out.push(`When the price is low, buyers lean to ${lows.map(g=>percent(g.from)).join(', ')} touch.`);
  return out});
 const rateUnit:Record<string,string>={'':'a kg','retail':'labour a g','qty':'a g','weight':'a unit'};
 const rateLabel=(g:FcGroup)=>`${g.from===g.to?money(g.from):`${money(g.from)} – ${money(g.to)}`} ${rateUnit[rel?.rateType??'']??''}`;
 const meanings:[string,string][]=[
  ['Horizons','Tomorrow, the next 15 days, next calendar month and the next 30 days. Sales are totals over the span; the MCX price is the close on that day, or the month\'s average.'],
  ['Likely range','8 in 10 outcomes fell inside it when the same blend was tested on your past.'],
  ['Backtest error','At many past days the models were asked what came next; the share of real sales they missed, or how far off the price was.'],
  ['Weights','Each model\'s share of a horizon\'s prediction: the inverse square of its error there, so the model that has been right for that span counts most. Saved predictions that came true join in.'],
  ['Achievements and errors','Every day\'s predictions are saved. Once their days have passed they are checked: inside the range is an achievement, outside an error. Their lean (too high or too low) becomes a bounded correction for the next ones.'],
  ['MCX price','The default Gold or Silver futures contract on MCX (configured under MCX expiries, falling back to the nearest expiry), stored every trading hour (Monday to Friday, 9:00 to 23:55) and shown a kilogram for both metals.'],
  ['Elasticity','How many % the weight (or rupees) you sell moves when the metal is 1% dearer, from weekly sales and weekly prices with the trend of your business taken out.'],
  ['Sells more when','A touch, wastage, labour rate or product whose share of the weight rises with the price leans to a high price; one whose share falls leans to a low price (weekly correlation r, 12 weeks or more).'],
 ];
</script>

{#snippet head(Icon:typeof Gem,title:string,sub:string)}<div class="flex items-start gap-3 border-b px-4 py-3"><Icon class="mt-0.5 size-4 shrink-0"/><div class="min-w-0"><h2 class="font-semibold">{title}</h2><p class="label">{sub}</p></div></div>{/snippet}
{#snippet empty(text:string)}<p class="label px-4 py-3">{text}</p>{/snippet}
{#snippet tile(label:string,value:string,sub:string)}<div class="min-w-0 rounded-lg border p-4"><div class="label">{label}</div><div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{value}</div><div class="label mt-1">{sub}</div></div>{/snippet}
{#snippet horizonTile(h:FcHorizon,fmt:(v:number)=>string,forPrice:boolean)}
 <div class="min-w-0 rounded-lg border p-4">
  <div class="label">{horizonName(h,forPrice)}</div>
  <div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{fmt(h.value)}</div>
  <div class="label mt-1 tabular-nums">Likely {fmt(h.low)} – {fmt(h.high)}</div>
  <div class="label tabular-nums">{againstLast(h,fmt,forPrice)}</div>
  <div class="mt-2 border-t pt-2 text-xs">{track(h)}</div>
 </div>
{/snippet}
{#snippet weights(list:FcHorizon[],forPrice:boolean)}
 <section class="min-w-0 rounded-lg border">
  {@render head(BrainCircuit,'How the models are weighed','Each horizon trusts each model by the inverse square of its error there: tests on your past, joined by its live error once saved predictions come true.')}
  <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Model</th>{#each list as h (h.key)}<th class="num">{horizonName(h,forPrice)}</th>{/each}</tr></thead><tbody>
   {#each list[0]?.models??[] as m,i (m.key)}<tr><td class="pl-4 font-medium">{m.name}</td>{#each list as h (h.key)}{@const x=h.models[i]}<td class={['num',h===list[list.length-1]&&'pr-4']}><span class="font-semibold">{pct(x.weight)}</span><span class="label block">{modelNote(x)}</span></td>{/each}</tr>{/each}
  </tbody></Table.Root></div>
 </section>
{/snippet}
{#snippet groups(title:string,list:FcGroup[],labelOf:(g:FcGroup)=>string,about:string)}
 <section class="min-w-0 rounded-lg border">
  {@render head(Scale,title,about)}
  {#if list.length}<div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">{title}</th><th class="num">Weight sold</th><th class="num">Share</th><th class="num">Bills</th><th class="num">MCX it sold at</th><th class="num">Against all sales</th><th class="pr-4">Sells more when</th></tr></thead><tbody>
   {#each list as g (g.key)}<tr><td class="pl-4 font-medium" translate={g.label?'no':undefined}>{labelOf(g)}</td><td class="num">{grams(Math.round(g.weight))}</td><td class="num">{pct(g.share,1)}</td><td class="num">{g.bills}</td><td class="num">{kg(g.avgPrice)}</td><td class="num">{signed(g.priceGap)}</td><td class="pr-4">{g.lean==='high'?'The price is high':g.lean==='low'?'The price is low':'No clear lean'}{#if g.weeks>=12}<span class="label block">r = {g.corr.toFixed(2)} over {g.weeks} weeks</span>{/if}</td></tr>{/each}
  </tbody></Table.Root></div>{:else}{@render empty('Nothing to group yet.')}{/if}
 </section>
{/snippet}
{#snippet toggle(list:[string,string][],current:string,pick:(v:string)=>void,label:string)}<ToggleGroup.Root type="single" variant="outline" size="sm" value={current} onValueChange={v=>{if(v)pick(v)}} aria-label={label}>{#each list as [v,text] (v)}<ToggleGroup.Item value={v}>{text}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{/snippet}

<div class="grid gap-6">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <p class="label flex max-w-3xl items-start gap-2"><BrainCircuit class="mt-0.5 size-4 shrink-0"/>Predictions from your {store.metal.toLowerCase()} bills{fc?.symbol?` and the MCX ${fc.symbol.toLowerCase()} price, stored every trading hour`:''}. Each horizon blends several models by how right each has been; every prediction is checked once its days pass. A guide: check before you act.</p>
  <Button variant="outline" size="sm" disabled={loading} onclick={()=>load(true)}><RefreshCw data-icon="inline-start" class={loading?'animate-spin':''}/>{loading?'Working…':'Work it out again'}</Button>
 </div>
 <Tabs.Root value={tab} onValueChange={v=>{if(v)open(v as Tab)}}>
  <Tabs.List class="no-scrollbar w-full justify-start overflow-x-auto" aria-label="Predictions">
   {#each tabs as [t,label,Icon] (t)}<Tabs.Trigger value={t} class="shrink-0"><Icon class="size-4"/>{label}</Tabs.Trigger>{/each}
  </Tabs.List>
 </Tabs.Root>

 {#if failed&&!fc}<div class="grid justify-items-center gap-3 rounded-lg border px-4 py-10 text-center"><p class="font-medium">The predictions could not be worked out</p><p class="label">{failed}</p><Button variant="outline" onclick={()=>load()}>Try again</Button></div>
 {:else if !fc}<p class="label rounded-lg border px-4 py-10 text-center">Collecting your bills and the MCX prices, testing the models…</p>
 {:else if tab==='sales'}
  {#if !sales?.ready}<p class="label rounded-lg border px-4 py-10 text-center">{sales?.reason??'Not enough sales yet.'}</p>
  {:else}
   <div class="flex flex-wrap items-center justify-between gap-3">
    <p class="text-sm">Today so far <span class="font-semibold tabular-nums">{show(sales.todaySoFar)}</span> of about <span class="font-semibold tabular-nums">{show(sales.todayValue)}</span> expected.</p>
    {#if measures.length>1}{@render toggle(measures,activeMeasure,v=>measure=v as 'amount'|'weight','Measure')}{/if}
   </div>
   <div class="grid grid-cols-2 gap-4 lg:grid-cols-4">{#each sales.horizons as h (h.key)}{@render horizonTile(h,v=>show(v),false)}{/each}</div>
   <section class="min-w-0 rounded-lg border">
    {@render head(TrendingUp,activeMeasure==='weight'?'Weight sold a day':'Sales a day','The last 60 days as they were, then the next 30 expected (dashed) inside their likely range.')}
    <div class="p-4"><LineChart points={salesPoints} format={v=>show(v)} tick={axis} dateOf={shortDay} label={`${activeMeasure==='weight'?'Weight sold':'Sales'} a day, past 60 days and next 30`}/></div>
    <Collapsible.Root class="border-t px-4 py-3"><Collapsible.Trigger class="label cursor-pointer hover:text-black">Show day by day</Collapsible.Trigger>
     <Collapsible.Content><div class="overflow-x-auto"><Table.Root class="data-table mt-2 w-full"><thead><tr><th>Day</th><th class="num">Expected</th><th class="num">Likely range</th>{#if price}<th class="num">MCX expected</th>{/if}</tr></thead><tbody>{#each sales.days as d (d.day)}<tr><td>{dateLabel(d.day)}</td><td class="num">{show(d.value??0)}</td><td class="num">{show(d.low??0)} – {show(d.high??0)}</td>{#if price}<td class="num">{d.price?kg(d.price):'—'}</td>{/if}</tr>{/each}</tbody></Table.Root></div></Collapsible.Content>
    </Collapsible.Root>
   </section>
   {#if sales.priceEffect!==undefined}<p class="label rounded-lg border px-4 py-3">The price regression reads your past this way: with MCX 1% above its year's average, a day's {activeMeasure==='weight'?'weight sold':'sales'} run about {Math.abs(sales.priceEffect*100).toFixed(2)}% of a usual day {sales.priceEffect<0?'lower':'higher'}. The price-adjusted model applies your elasticity to the MCX price expected each day ahead.</p>{/if}
   {@render weights(sales.horizons,false)}
  {/if}
 {:else if tab==='profit'}
  {#if !profit?.ready}<p class="label rounded-lg border px-4 py-10 text-center">{profit?.reason??'Add purchase cost or wastage in AI → Statistics so real profit can be tracked and predicted.'}</p>
  {:else}
   <div class="flex flex-wrap items-center justify-between gap-3">
    <p class="text-sm">Today's real profit so far <span class="font-semibold tabular-nums">{showProfit(profit.todaySoFar)}</span> of about <span class="font-semibold tabular-nums">{showProfit(profit.todayValue)}</span> expected.</p>
    {#if profitMeasures.length>1}{@render toggle(profitMeasures,activeProfitMeasure,v=>profitMeasure=v as 'amount'|'fine','Measure')}{/if}
   </div>
   <div class="grid grid-cols-2 gap-4 lg:grid-cols-4">{#each profit.horizons as h (h.key)}{@render horizonTile(h,showProfit,false)}{/each}</div>
   <section class="min-w-0 rounded-lg border">
    {@render head(Coins,activeProfitMeasure==='fine'?'Real profit in fine weight a day':'Real profit a day','The last 60 days from Statistics (using billed touch, wastage and rate minus stock touch and saved purchase cost), then the next 30 expected (dashed) inside their likely range.')}
    <div class="p-4"><LineChart points={profitPoints} format={showProfit} tick={axisProfit} dateOf={shortDay} label={`Real profit (${activeProfitMeasure==='fine'?'fine weight':'rupees'}) a day, past 60 days and next 30`}/></div>
    <Collapsible.Root class="border-t px-4 py-3"><Collapsible.Trigger class="label cursor-pointer hover:text-black">Show day by day</Collapsible.Trigger>
     <Collapsible.Content><div class="overflow-x-auto"><Table.Root class="data-table mt-2 w-full"><thead><tr><th>Day</th><th class="num">Expected</th><th class="num">Likely range</th>{#if price}<th class="num">MCX expected</th>{/if}</tr></thead><tbody>{#each profit.days as d (d.day)}<tr><td>{dateLabel(d.day)}</td><td class="num">{showProfit(d.value??0)}</td><td class="num">{showProfit(d.low??0)} – {showProfit(d.high??0)}</td>{#if price}<td class="num">{d.price?kg(d.price):'—'}</td>{/if}</tr>{/each}</tbody></Table.Root></div></Collapsible.Content>
    </Collapsible.Root>
   </section>
   {@render weights(profit.horizons,false)}
  {/if}
 {:else if tab==='price'}
  {#if !fc.symbol}<p class="label rounded-lg border px-4 py-10 text-center">{store.metal} follows no MCX contract, so there is no price to predict.</p>
  {:else if !price}<p class="label rounded-lg border px-4 py-10 text-center">MCX {fc.symbol.toLowerCase()} prices are being collected: the server fills two years of history shortly after it starts, then stores every trading hour. Work it out again in a few minutes.</p>
  {:else}
   <!-- A price a kilogram runs long (₹1,25,35,000.00/kg): one tile a row on a phone. -->
   <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
    {@render tile(`MCX ${price.symbol.toLowerCase()} now`,kg(price.now),`Contract ${dateLabel(price.expiry)} · ${price.nowAt?hourOf(price.nowAt):''}`)}
    {@render tile('Last session',signed(price.change1,2),`A usual session moves ${pct(price.vol,2)}`)}
    {@render tile('7 days',signed(price.change7),'Against a week ago')}
    {@render tile('30 days',signed(price.change30),'Against a month ago')}
   </div>
   <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">{#each price.horizons as h (h.key)}{@render horizonTile(h,kg,true)}{/each}</div>
   <section class="min-w-0 rounded-lg border">
    {@render head(Gem,'Every stored hour, the last 7 days','The last price of each trading hour, a kilogram.')}
    <div class="p-4"><LineChart points={hourPoints} format={kg} tick={axisKg} dateOf={hourOf} zero={false} label="MCX price each trading hour, last 7 days"/></div>
   </section>
   <section class="min-w-0 rounded-lg border">
    {@render head(Gem,'Daily close and the next 30 days','The last 120 closes, then the blend\'s expected path (dashed) inside its likely range.')}
    <div class="p-4"><LineChart points={pricePoints} format={kg} tick={axisKg} dateOf={shortDay} zero={false} label="MCX daily close, past 120 days and next 30 expected"/></div>
    <Collapsible.Root class="border-t px-4 py-3"><Collapsible.Trigger class="label cursor-pointer hover:text-black">Show day by day</Collapsible.Trigger>
     <Collapsible.Content><div class="overflow-x-auto"><Table.Root class="data-table mt-2 w-full"><thead><tr><th>Day</th><th class="num">Expected</th><th class="num">Likely range</th></tr></thead><tbody>{#each price.days as d (d.day)}<tr><td>{dateLabel(d.day)}</td><td class="num">{kg(d.value??0)}</td><td class="num">{kg(d.low??0)} – {kg(d.high??0)}</td></tr>{/each}</tbody></Table.Root></div></Collapsible.Content>
    </Collapsible.Root>
   </section>
   {@render weights(price.horizons,true)}
  {/if}
 {:else if tab==='relations'}
  {#if !rel?.ready}<p class="label rounded-lg border px-4 py-10 text-center">{rel?.reason??'Not enough data yet.'}</p>
  {:else}
   <section class="min-w-0 rounded-lg border">
    {@render head(Activity,'What the price does to your sales',`From the last two years of your ${store.metal.toLowerCase()} sales and the MCX price on each day.`)}
    <ul class="grid gap-2 px-4 py-3 text-sm">{#each said as s,i (i)}<li class="flex gap-2"><span class="label tabular-nums">{i+1}</span><span>{s}</span></li>{:else}<li class="label">No clear relation yet.</li>{/each}</ul>
   </section>
   <div class="grid grid-cols-2 gap-4 lg:grid-cols-4">
    {@render tile('Elasticity, weight',rel.weeks>=12?rel.elasticity.toFixed(2):'—',rel.weeks>=12?`% for 1% dearer · ${pValue(rel.elasticityP)}`:'Needs 12 weeks')}
    {@render tile('Elasticity, rupees',rel.weeks>=12?rel.amountElasticity.toFixed(2):'—',rel.weeks>=12?`% for 1% dearer · ${pValue(rel.amountElasticityP)}`:'Needs 12 weeks')}
    {@render tile('Weekly correlation',rel.corr.toFixed(2),`Price against weight, ${rel.weeks} weeks · ${pValue(rel.corrP)}`)}
    {@render tile('Fit',pct(rel.r2),'Of weekly weight the price and trend explain')}
   </div>
   <div class="grid gap-6 lg:grid-cols-2">
    <section class="min-w-0 rounded-lg border">
     {@render head(Activity,'Days the price moved','Weekdays only. Weight and rupees sold against a usual day of that weekday (100% = usual).')}
     <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">MCX that day</th><th class="num">Days</th><th class="num">Weight</th><th class="num pr-4">Rupees</th></tr></thead><tbody>
      {#each rel.moves as m (m.key)}<tr><td class="pl-4 font-medium">{m.key==='falling'?'Fell over 0.4%':m.key==='rising'?'Rose over 0.4%':'Held within 0.4%'}</td><td class="num">{m.days}</td><td class="num">{m.days?of(m.index):'—'}</td><td class="num pr-4">{m.days?of(m.amountIndex):'—'}</td></tr>{/each}
     </tbody></Table.Root></div>
    </section>
    <section class="min-w-0 rounded-lg border">
     {@render head(Activity,'How long buyers take to react','The price move over the days before a sale day against that day\'s weight sold (correlation r).')}
     <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Move over</th><th class="num">r</th><th class="num">Days</th><th class="pr-4">Sure?</th></tr></thead><tbody>
      {#each rel.lags as l (l.days)}<tr><td class="pl-4 font-medium">{l.days} day{l.days===1?'':'s'}</td><td class="num">{l.corr.toFixed(2)}</td><td class="num">{l.n}</td><td class="pr-4">{l.p<0.05?'Yes':l.p<0.15?'Maybe':'No'} <span class="label">({pValue(l.p)})</span></td></tr>{/each}
     </tbody></Table.Root></div>
    </section>
   </div>
   <section class="min-w-0 rounded-lg border">
    {@render head(Gem,'Sales by price band','Five bands with equal days: weight, rupees and bills a day at each MCX level.')}
    <ol class="grid gap-2 p-4">{#each rel.bands as b (b.from)}<li class="grid grid-cols-[minmax(0,11rem)_minmax(0,1fr)_auto] items-center gap-3 text-sm"><span class="tabular-nums">{kg(b.from)} – {kg(b.to)}</span><span class="block h-2 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${b.weight/bandTop*100}%`}></span></span><span class="text-right tabular-nums">{grams(Math.round(b.weight))} · {money(Math.round(b.amount))} · {b.bills.toFixed(1)} bills<span class="label block">{of(b.index)} of usual · {b.days} days</span></span></li>{/each}</ol>
   </section>
   {@render groups('Products',rel.products,g=>g.label||'Product','Your 12 best sellers by weight: the MCX price their sales met and whether they sell more when the price is high or low.')}
  {/if}
 {:else if tab==='groups'}
  {#if !rel?.ready}<p class="label rounded-lg border px-4 py-10 text-center">{rel?.reason??'Not enough data yet.'}</p>
  {:else}
   {@render groups('Purity (touch)',rel.purity,g=>percent(g.from),'Which touch sells, the price it sold at against all your sales, and how its share moves with the price.')}
   {@render groups('Wastage',rel.wastage,g=>percent(g.from),'The wastage your sales carried: which levels sell, and at what price.')}
   {@render groups('Labour rate',rel.rates,rateLabel,'Your labour rates: each rate when you use a few, else five bands with equal lines.')}
  {/if}
 {:else if tab==='patterns'}
  {@const p=fc.patterns}
  <div class="grid gap-6 lg:grid-cols-2">
   <section class="min-w-0 rounded-lg border">
    {@render head(CalendarRange,'By weekday','Sales a day, the last 26 weeks.')}
    <ol class="grid gap-2 p-4">{#each weekdays as d,i (d)}<li class="grid grid-cols-[6rem_minmax(0,1fr)_auto] items-center gap-3 text-sm"><span>{d}</span><span class="block h-2 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${Math.max(0,p.weekday[i])/dayTop*100}%`}></span></span><span class="text-right tabular-nums">{money(Math.round(p.weekday[i]))}{#if fc.sales.weight}<span class="label block">{grams(Math.round(p.weekdayWeight[i]))}</span>{/if}</span></li>{/each}</ol>
   </section>
   <section class="min-w-0 rounded-lg border">
    {@render head(CalendarRange,'By part of the month','Sales a day, the last year.')}
    <ol class="grid gap-2 p-4">{#each ['Days 1–10','Days 11–20','Days 21–31'] as d,i (d)}<li class="grid grid-cols-[6rem_minmax(0,1fr)_auto] items-center gap-3 text-sm"><span>{d}</span><span class="block h-2 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${Math.max(0,p.monthPart[i])/partTop*100}%`}></span></span><span class="tabular-nums">{money(Math.round(p.monthPart[i]))}</span></li>{/each}</ol>
    <p class="label border-t px-4 py-3">{#if p.trend.p<0.1}Weekly weight sold is {p.trend.slope>0?'rising':'falling'} by about {pct(Math.abs(p.trendShare),1)} of a usual week each week ({pValue(p.trend.p)}).{:else}Weekly weight sold shows no sure trend over the last 26 weeks.{/if}</p>
   </section>
  </div>
  <section class="min-w-0 rounded-lg border">
   {@render head(CalendarRange,'The past 12 months','What sold each month and the MCX price it sold under.')}
   <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Month</th><th class="num">Sales</th>{#if fc.sales.weight}<th class="num">Weight</th>{/if}<th class="num">Bills</th><th class="num pr-4">Average MCX</th></tr></thead><tbody>
    {#each p.months as m (m.month)}<tr><td class="pl-4">{monthName(m.month+'-01')}</td><td class="num">{money(Math.round(m.amount))}</td>{#if fc.sales.weight}<td class="num">{grams(Math.round(m.weight))}</td>{/if}<td class="num">{m.bills}</td><td class="num pr-4">{m.price?kg(m.price):'—'}</td></tr>{/each}
   </tbody></Table.Root></div>
  </section>
 {:else if tab==='record'}
  {@const r=fc.record}
  {@const d=fc.data}
  <div class="grid grid-cols-2 gap-4 lg:grid-cols-4">
   {@render tile('Achievements',`${r.hits}`,`Of ${r.judged} checked predictions inside their range`)}
   {@render tile('Errors',`${r.judged-r.hits}`,'Outside their range')}
   {@render tile('Accuracy',r.judged?pct(r.accuracy):'—',`${r.pending} waiting for their days to pass`)}
   {@render tile('Streak',`${r.streak}`,"Tomorrow's sales right in a row")}
  </div>
  <section class="min-w-0 rounded-lg border">
   {@render head(CircleCheck,'By horizon','What each kind of prediction achieved; its lean becomes the correction applied to the next ones.')}
   {#if r.rows.length}<div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Prediction</th><th class="num">Checked</th><th class="num">Achieved</th><th class="num">Error</th><th class="num pr-4">Correction</th></tr></thead><tbody>
    {#each r.rows as x (x.kind+x.measure+x.horizon)}<tr><td class="pl-4 font-medium">{kindLabel(x.kind,x.measure)} · {horizonName({key:x.horizon,from:fc.today},x.kind==='price')}</td><td class="num">{x.judged}</td><td class="num">{x.hits} ({pct(x.hits/Math.max(x.judged,1))})</td><td class="num">{pct(x.error,1)}</td><td class="num pr-4">{signed(x.bias-1)}</td></tr>{/each}
   </tbody></Table.Root></div>{:else}{@render empty('Predictions are saved from today; the first are checked tomorrow.')}{/if}
  </section>
  <section class="min-w-0 rounded-lg border">
   {@render head(CircleCheck,'Latest checked','The predictions checked last, against what happened.')}
   {#if r.recent.length}<div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="pl-4">Made</th><th>Prediction</th><th class="num">Predicted</th><th class="num">Actual</th><th class="num">Off</th><th class="pr-4">Result</th></tr></thead><tbody>
    {#each r.recent as s (s.id)}<tr><td class="pl-4">{dateLabel(s.made)}</td><td>{savedName(s)}<span class="label block">{s.from===s.to?dateLabel(s.from):`${dateLabel(s.from)} – ${dateLabel(s.to)}`}</span></td><td class="num">{valueOf(s.kind,s.measure,s.predicted)}<span class="label block">{valueOf(s.kind,s.measure,s.low)} – {valueOf(s.kind,s.measure,s.high)}</span></td><td class="num">{valueOf(s.kind,s.measure,s.actual)}</td><td class="num">{pct(s.error,1)}</td><td class="pr-4"><span class="inline-flex items-center gap-1 text-xs font-medium">{#if s.hit}<CircleCheck class="size-3.5 text-green-600"/>Achieved{:else}<CircleX class="size-3.5 text-red-700"/>Error{/if}</span></td></tr>{/each}
   </tbody></Table.Root></div>{:else}{@render empty('Nothing checked yet.')}{/if}
  </section>
  <section class="min-w-0 rounded-lg border">
   {@render head(Database,'What was collected','Everything the predictions read, from your books, the MCX store and the statistics database.')}
   <dl class="grid grid-cols-2 gap-x-4 gap-y-2 px-4 py-3 text-sm sm:grid-cols-3 lg:grid-cols-5">
    {#each [['Sale bills',d.bills],['Bill lines',d.lines],['Days with sales',d.saleDays],['Days of history',d.historyDays],['Products',d.products],['Customers',d.customers],['MCX days stored',d.mcxDays],['MCX hours stored',d.mcxHours],['Predictions saved here',d.saved],['In the statistics database',d.statistics]] as [k,v] (k)}<div><dt class="label">{k}</dt><dd class="font-semibold tabular-nums">{Number(v).toLocaleString('en-IN')}</dd></div>{/each}
   </dl>
   <p class="label border-t px-4 py-3">From {dateLabel(d.firstDay)}. Worked out {new Date(fc.computedAt).toLocaleString('en-IN')} in {(fc.ms/1000).toFixed(1)} s.</p>
  </section>
 {/if}
 {#if fc}
  <Collapsible.Root class="rounded-lg border px-4 py-3"><Collapsible.Trigger class="w-full cursor-pointer text-left font-medium">What the numbers mean</Collapsible.Trigger><Collapsible.Content><dl class="mt-3 grid gap-x-4 gap-y-2 text-sm sm:grid-cols-[minmax(0,14rem)_minmax(0,1fr)]">{#each meanings as [term,text] (term)}<dt class="font-medium">{term}</dt><dd class="label">{text}</dd>{/each}</dl></Collapsible.Content></Collapsible.Root>
 {/if}
</div>
