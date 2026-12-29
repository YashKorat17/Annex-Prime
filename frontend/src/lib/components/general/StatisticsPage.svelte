<script lang="ts">
 import { onDestroy, onMount, untrack } from 'svelte';
 import { CalendarClock, Flame, PackageOpen, Scale, ShoppingCart, TrendingDown, TrendingUp, Users, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Table from '$lib/components/ui/table';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import SeriesChart from './SeriesChart.svelte';
 import { fit } from '$lib/fit';
 import { sendReorder, type ReorderSent } from '$lib/ai';
 import { loadEarned, loadExpected, type Earned, type Expected, type Refill } from '$lib/statistics';
 import { canRead, canWrite, dateLabel, grams, hasFeature, money, percent, today } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // /ai (Statistics, v2.00) in the words of a shop: what was earned, what to expect, what sells, who buys, what to buy. The server
 // works everything out and keeps its mathematics to itself (plain.rs); one figure is shown for each question, never the several
 // ways it was reached. Gold and silver are counted in fine, the money earned on labour beside it; imitation metals in money.
 let {store}:{store:WorkspaceStore}=$props();
 let role=$derived(store.user?.role??'');

 // The time looked at: a tile picks it, or any two dates do. The chart and the customers follow it.
 type Pick='today'|'week'|'month'|'year'|'custom';
 const names:Record<Pick,string>={today:'Today',week:'Last 7 days',month:'This month',year:'This year',custom:'Your dates'};
 // Come back to, the page stands as it was left, figures and all, and looks quietly whether they moved since.
 type Kept={picked:Pick;from:string;to:string;aheadKey:string;refillLimit:number;weightLimit:number;earned:Earned|null;expected:Expected|null};
 const memory=pageMemory<Kept>('statistics'),was=memory.was;
 let picked=$state<Pick>(was?.picked??'month');let from=$state(was?.from??`${today().slice(0,8)}01`);let to=$state(was?.to??today());
 let earned=$state.raw<Earned|null>(was?.earned??null);let expected=$state.raw<Expected|null>(was?.expected??null);
 let loading=$state(false);let failed=$state('');let failedAhead=$state('');let asked=0;
 // quietly: nobody asked for it, so nothing on the page moves unless the figures that come are other ones than those shown.
 let shownText=was?.earned?JSON.stringify(was.earned):'';
 async function load(quietly=false){const n=++asked;if(!quietly)loading=true;
  try{const d=await loadEarned(store.metal,from,to);if(n===asked){const text=JSON.stringify(d);if(text!==shownText){shownText=text;earned=d}failed=''}}
  catch(e){if(n===asked&&(!quietly||loading))failed=(e as Error).message}finally{if(n===asked)loading=false}}
 async function loadAhead(){failedAhead='';try{expected=await loadExpected(store.metal)}catch(e){failedAhead=(e as Error).message}}
 onMount(()=>{void load(!!was?.earned);void loadAhead()});
 $effect(()=>memory.keep({picked,from,to,aheadKey,refillLimit,weightLimit,earned,expected}));
 function pick(key:Pick){const f=earned?.frames.find(x=>x.key===key);if(!f)return;picked=key;from=f.from;to=f.to;void load()}
 function between(e:SubmitEvent){e.preventDefault();if(from>to)[from,to]=[to,from];picked='custom';void load()}
 // The figures load again only when the books changed: another tab, device or person saved a bill, a payment or stock, once for a
 // burst of changes. No clock does it, and no other live update either (a printer that comes online, a notice, an upload), which up to
 // v2.01 each loaded the page again. all: the live updates were cut off for a while, so what was missed is looked for quietly.
 const books=['records','settlements','melting','aes','all'];const bookChanges=()=>books.map(x=>store.changes[x]??0).join();
 let seen=untrack(bookChanges);let timer:ReturnType<typeof setTimeout>|undefined;
 $effect(()=>{const now=bookChanges();if(now===seen)return;seen=now;clearTimeout(timer);timer=setTimeout(()=>void load(true),1500)});
 onDestroy(()=>clearTimeout(timer));

 let imit=$derived(earned?.imitation??false);
 const main=(v:number)=>imit?money(v):`${grams(v)} fine`;
 const short=(d:string)=>dateLabel(d).replace(/ \d{4}$/,'');
 const monthName=(m:string)=>new Date(`${m}-01T12:00:00`).toLocaleDateString('en-IN',{month:'short',year:'numeric'});
 const span=(a:string,b:string)=>a===b?dateLabel(a):`${short(a)} – ${dateLabel(b)}`;
 const daysIn=(a:string,b:string)=>Math.round((Date.parse(b)-Date.parse(a))/86_400_000)+1;
 // How a figure stands against the one before it, in words; under 2% is no difference to speak of.
 const against=(now:number,was:number)=>{if(was<=0)return null;const p=Math.round((now-was)*100/was);return {up:p>=2,down:p<=-2,text:p>=2?`${p}% more`:p<=-2?`${-p}% less`:'About the same'}};
 let months=$derived(earned?.chart[0]?.at.length===7);

 let aheadKey=$state(was?.aheadKey??'30d');
 const aheadNames:Record<string,string>={day:'Tomorrow','15d':'Next 15 days','30d':'Next 30 days',month:'Next month'};
 let ahead=$derived(expected?.ahead?.find(x=>x.key===aheadKey)??expected?.ahead?.[0]??null);

 const trends:[string,'products'|'categories'][]=[['Trending products','products'],['Trending categories','categories']];
 const times=(n:number)=>n>=9.99?'New':n>=2?`${n.toFixed(1).replace('.0','')} times its usual`:`${Math.round((n-1)*100)}% more than usual`;

 // ---------- what to refill ----------
 const whens:Record<Refill['when'],{label:string;tone:string}>={now:{label:'Order now',tone:'bg-destructive/10 text-destructive'},soon:{label:'Order soon',tone:'bg-amber-500/15 text-amber-800'},planned:{label:'Order later',tone:'bg-muted text-foreground'}};
 const lasts=(r:Refill)=>r.stockMg<=0?'Finished':r.lastsDays===null?'':r.lastsDays<1?'Finishes today':r.lastsDays===1?'Lasts 1 day':`Lasts ${r.lastsDays} days`;
 let refillLimit=$state(was?.refillLimit??10);let weightLimit=$state(was?.weightLimit??10);
 // Orders are made for the rows ticked, one to each supplier; a row whose usual supplier or, in gold and silver, touch
 // is not known is ordered by hand.
 let canOrder=$derived(canWrite(role,'orders')&&hasFeature('orders'));
 let ticked=$state<string[]>([]);let ordered=$state<string[]>([]);let confirming=$state(false);let sending=$state(false);let sent=$state<ReorderSent[]>([]);
 const orderable=(r:Refill)=>canOrder&&!!r.vendor&&r.buyMg>0&&(imit||r.touches.length>0)&&!ordered.includes(r.id);
 let orders=$derived.by(()=>{const by=new Map<string,{vendorId:string;vendor:string;lines:{productId:string;name:string;touchBps:number;weightMg:number}[]}>();
  for(const r of expected?.refill??[]){if(!r.vendor||!ticked.includes(r.id)||!orderable(r))continue;
   const o=by.get(r.vendor.id)??{vendorId:r.vendor.id,vendor:r.vendor.name,lines:[]};
   for(const t of r.touches.length?r.touches:[{touchBps:0,weightMg:r.buyMg}])o.lines.push({productId:r.id,name:r.name,...t});by.set(r.vendor.id,o)}
  return [...by.values()]});
 async function order(){sending=true;const ids=ticked;
  try{const reply=await sendReorder(store.metal,orders.map(o=>({vendorId:o.vendorId,lines:o.lines.map(l=>({productId:l.productId,touchBps:l.touchBps,weightMg:l.weightMg}))})));
   sent=[...sent,...reply.data];ordered=[...ordered,...ids];ticked=[];confirming=false;toast.success(reply.message);void store.refresh().catch(()=>{/* the next reload catches up */})}
  catch(e){toast.error((e as Error).message)}finally{sending=false}}

 // ---------- the weight that should sell ----------
 // MCX is said as the market says it: gold for 10 g, silver and the rest for a kg.
 const rate=(paiseKg:number)=>store.metal==='Gold'?`${money(Math.round(paiseKg/100))} for 10 g`:`${money(paiseKg)} for 1 kg`;
 let price=$derived(expected?.weights.price??null);
</script>

{#snippet head(Icon:typeof Wallet,name:string,about:string)}<div class="min-w-0"><h3 class="flex items-center gap-2 font-semibold"><Icon class="size-4 shrink-0"/>{name}</h3>{#if about}<p class="label">{about}</p>{/if}</div>{/snippet}
{#snippet change(now:number,was:number,than:string)}{const c=$derived(against(now,was))}{#if c}<span class={['inline-flex items-center gap-1',c.up?'text-emerald-700':c.down?'text-destructive':'text-muted-foreground']}>{#if c.up}<TrendingUp class="size-3.5 shrink-0"/>{:else if c.down}<TrendingDown class="size-3.5 shrink-0"/>{/if}<span>{c.text}</span></span> <span class="label">{than}</span>{/if}{/snippet}
{#snippet waiting(rows:number)}{#if failedAhead}<p class="text-destructive text-sm" role="alert">{failedAhead}</p><Button size="sm" variant="outline" class="justify-self-start" onclick={()=>void loadAhead()}>Try again</Button>{:else}{#each Array(rows) as _,i (i)}<Skeleton class="h-9 w-full"/>{/each}{/if}{/snippet}
{#snippet product(id:string|undefined,name:string,code:string|undefined)}{#if id}<a class="font-medium hover:underline" translate="no" href={`/products/${id}`}>{name}</a>{:else}<span class="font-medium" translate="no">{name}</span>{/if}{#if code}<span class="label ml-1.5" translate="no">{code}</span>{/if}{/snippet}
{#snippet when(r:Refill)}<span class={['inline-flex shrink-0 rounded px-1.5 py-0.5 text-xs font-medium',ordered.includes(r.id)?'bg-emerald-500/15 text-emerald-700':whens[r.when].tone]}>{ordered.includes(r.id)?'Ordered':whens[r.when].label}</span>{/snippet}
{#snippet tick(r:Refill)}{#if canOrder}<Checkbox disabled={!orderable(r)} checked={ticked.includes(r.id)} aria-label={`Order ${r.name}`} title={!r.vendor?'No supplier known yet':!imit&&!r.touches.length?'No touch known yet':undefined} onCheckedChange={v=>ticked=v?[...ticked,r.id]:ticked.filter(x=>x!==r.id)}/>{/if}{/snippet}

<div class="grid gap-4">
 <div><h2 class="text-2xl font-semibold tracking-tight">Statistics</h2><p class="label">What you earned, what to expect, what sells, who buys, and what to buy next.</p></div>
 {#if failed}<div class="flex flex-wrap items-center justify-between gap-2 rounded-2xl border px-3 py-2"><p class="text-destructive text-sm" role="alert">{failed}</p><Button size="sm" variant="outline" onclick={()=>void load()}>Try again</Button></div>{/if}

 <section class="grid gap-4 rounded-2xl border bg-white p-4">
  {@render head(Wallet,'Profit',imit?'What you earned after the cost of what you sold.':'What you earned, in fine, after the cost of what you sold. Labour is the money earned beside it.')}
  <div class="grid grid-cols-2 gap-2 lg:grid-cols-4">
   {#if earned}{#each earned.frames as f (f.key)}{const on=$derived(picked===f.key)}<button type="button" aria-pressed={on} onclick={()=>pick(f.key as Pick)} class={['grid min-w-0 content-start gap-1 rounded-2xl border p-3 text-left',on?'border-foreground bg-muted/50':'hover:bg-muted/40']}>
    <span class="label">{names[f.key as Pick]}</span><span class={['text-lg font-semibold tabular-nums',f.profit<0&&'text-destructive']} {@attach fit}>{main(f.profit)}</span>
    {#if !imit&&f.labourPaise}<span class="text-sm tabular-nums">{money(f.labourPaise)} <span class="label">labour</span></span>{/if}
    <span class="label">{f.bills===1?'1 bill':`${f.bills} bills`}</span>
    {#if f.before!==null}<span class="text-xs">{@render change(f.profit,f.before,f.key==='today'?'than yesterday':`than the ${daysIn(f.from,f.to)} days before`)}</span>{/if}
   </button>{/each}{:else if !failed}{#each Array(4) as _,i (i)}<Skeleton class="h-28 w-full"/>{/each}{/if}
  </div>
  <form class="flex flex-wrap items-end gap-2" onsubmit={between}>
   <label class="field"><span class="label">From</span><Input type="date" required max={today()} bind:value={from}/></label>
   <label class="field"><span class="label">To</span><Input type="date" required max={today()} bind:value={to}/></label>
   <Button type="submit" variant="outline" disabled={loading}>Show</Button>
  </form>
  {#if earned}{const p=$derived(earned.period)}<div class={['grid gap-3',loading&&'opacity-60']}>
   <div class="flex flex-wrap items-baseline gap-x-4 gap-y-1"><span class="font-medium">{names[picked]}</span><span class="label">{span(p.from,p.to)}</span>
    <span class="text-sm"><span class="label">Profit</span> <strong class="tabular-nums">{main(p.profit)}</strong></span>
    {#if !imit}<span class="text-sm"><span class="label">Labour</span> <strong class="tabular-nums">{money(p.labourPaise)}</strong></span>{/if}
    <span class="text-sm"><span class="label">Sold</span> <strong class="tabular-nums">{main(p.sales)}</strong></span></div>
   {#if earned.chart.some(x=>x.profit)}<SeriesChart label="Profit" xs={earned.chart.map(x=>x.at)} series={[{name:'Profit',values:earned.chart.map(x=>x.profit),slot:1,bars:true}]} format={main} tick={v=>imit?money(Math.round(v)):grams(Math.round(v))} dateOf={x=>months?monthName(x):short(x)} height={200}/>
   {:else}<p class="label rounded-2xl border py-8 text-center">No sales in this time.</p>{/if}
  </div>{/if}
 </section>

 <!-- What is expected is learned from every bill, so a role that does not see retail bills is not shown it. -->
 {#if canRead(role,'retail')}<section class="grid gap-3 rounded-2xl border bg-white p-4">
  <div class="flex flex-wrap items-start justify-between gap-3">{@render head(CalendarClock,'Profit to expect','Worked out from your own bills, twice a day.')}
   {#if expected?.ahead}<ToggleGroup.Root type="single" variant="outline" size="sm" class="flex-wrap" value={ahead?.key} onValueChange={v=>{if(v)aheadKey=v}} aria-label="Time ahead">{#each expected.ahead as x (x.key)}<ToggleGroup.Item value={x.key} class="px-3">{aheadNames[x.key]}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{/if}</div>
  {#if ahead}<div class="grid gap-1"><span class="label">{span(ahead.from,ahead.to)}</span><span class="text-2xl font-semibold tabular-nums" {@attach fit}>{main(ahead.value)}</span>
   <p class="text-sm">Most likely between <strong class="tabular-nums">{main(ahead.low)}</strong> and <strong class="tabular-nums">{main(ahead.high)}</strong>.</p>
   <p class="text-sm"><span class="label">{ahead.days===1?'Yesterday':`Last ${ahead.days} days`}</span> <strong class="tabular-nums">{main(ahead.last)}</strong>{#if ahead.days>1}<span class="ml-3">{@render change(ahead.value,ahead.last,'than those days')}</span>{/if}</p></div>
  {:else if expected}<p class="label">AnnexOne needs a few more weeks of bills before it can tell.</p>
  {:else}{@render waiting(2)}{/if}
 </section>{/if}

 <div class="grid gap-4 lg:grid-cols-2">
  {#each trends as [name,key] (key)}<section class="grid min-w-0 content-start gap-3 rounded-2xl border bg-white p-4">
   {@render head(Flame,name,'Selling more in the last 14 days than they usually do.')}
   {#if expected}<ul class="grid divide-y">{#each expected.trending[key] as t (t.id??t.name)}<li class="flex items-center justify-between gap-3 py-2"><div class="min-w-0">{@render product(t.id,t.name,t.code)}<div class="label">{imit?money(t.sold):`${grams(t.sold)} fine`} · {`${t.bills} bills`}</div></div><span class="shrink-0 rounded bg-emerald-500/15 px-1.5 py-0.5 text-xs font-medium text-emerald-700">{times(t.times)}</span></li>{:else}<li class="label py-4 text-center">Nothing sells more than usual now.</li>{/each}</ul>
   {:else}{@render waiting(4)}{/if}
  </section>{/each}
 </div>

 {#if earned?.customers}<section class="grid gap-3 rounded-2xl border bg-white p-4">
  {@render head(Users,'Top customers',`${names[picked]} · ${span(earned.period.from,earned.period.to)}`)}
  <ol class={['grid divide-y',loading&&'opacity-60']}>{#each earned.customers as x,i (x.key)}<li class="flex items-center gap-3 py-2"><span class="label w-5 shrink-0 text-right tabular-nums">{i+1}</span>
   <div class="min-w-0 flex-1"><div class="truncate">{#if x.id}<a class="font-medium hover:underline" translate="no" href={`/customers/${x.id}`}>{x.name}</a>{:else}<span class="font-medium" translate="no">{x.name}</span>{/if}</div><div class="label">{x.bills===1?'1 bill':`${x.bills} bills`}</div></div>
   <div class="shrink-0 text-right"><div class="font-semibold tabular-nums">{main(x.sales)}</div><div class="label tabular-nums">Profit {main(x.profit)}</div></div></li>{:else}<li class="label py-4 text-center">Nobody bought in this time.</li>{/each}</ol>
 </section>{/if}

 <section class="grid gap-3 rounded-2xl border bg-white p-4">
  <div class="flex flex-wrap items-start justify-between gap-3">{@render head(PackageOpen,'What to refill','What will finish in the next 30 days, and how much to buy so that it does not.')}
   {#if canOrder&&expected?.refill.length}<Button size="sm" disabled={!orders.length} onclick={()=>confirming=true}><ShoppingCart data-icon="inline-start"/>{orders.length>1?`Make ${orders.length} purchase orders`:'Make purchase order'}</Button>{/if}</div>
  {#if sent.length}<p class="rounded-2xl border bg-muted/40 px-3 py-2 text-sm">Orders made: {#each sent as o,i (o.id)}{i?', ':''}<a class="underline underline-offset-4" translate="no" href={`/orders/${o.id}`}>{o.code} · {o.vendor}</a>{/each}</p>{/if}
  {#if expected}{const rows=$derived(expected.refill.slice(0,refillLimit))}{#if rows.length}
   <div class="hidden overflow-x-auto md:block"><Table.Root class="data-table w-full"><thead><tr>{#if canOrder}<th><span class="sr-only">Order</span></th>{/if}<th>Product</th><th>When</th><th class="num">In stock</th><th class="num">Buy</th><th>Supplier</th></tr></thead><tbody>
    {#each rows as r (r.id)}<tr>{#if canOrder}<td class="w-8">{@render tick(r)}</td>{/if}<td>{@render product(r.id,r.name,r.code)}</td><td>{@render when(r)}{#if r.orderBy&&r.when!=='now'}<div class="label">by {short(r.orderBy)}</div>{/if}</td><td class="num tabular-nums">{grams(r.stockMg)}<div class="label">{lasts(r)}</div></td><td class="num font-semibold tabular-nums">{grams(r.buyMg)}{#if r.touches.length}<div class="label font-normal">{r.touches.map(t=>percent(t.touchBps)).join(', ')}</div>{/if}</td><td>{#if r.vendor}<span translate="no">{r.vendor.name}</span>{:else}<span class="label">Not known yet</span>{/if}{#if r.onOrderMg>0}<div class="label">{grams(r.onOrderMg)} already ordered</div>{/if}</td></tr>{/each}
   </tbody></Table.Root></div>
   <ul class="grid gap-2 md:hidden">{#each rows as r (r.id)}<li class="grid gap-1.5 rounded-2xl border p-3"><div class="flex items-start gap-2">{@render tick(r)}<div class="min-w-0 flex-1">{@render product(r.id,r.name,r.code)}</div>{@render when(r)}</div>
    <div class="flex items-baseline justify-between gap-3 text-sm"><span><span class="label">Buy</span> <strong class="tabular-nums">{grams(r.buyMg)}</strong></span><span class="text-right"><span class="label">In stock</span> <span class="tabular-nums">{grams(r.stockMg)}</span></span></div>
    <div class="flex items-baseline justify-between gap-3"><span class="label min-w-0 truncate" translate="no">{r.vendor?.name??''}</span><span class="label shrink-0">{lasts(r)}</span></div></li>{/each}</ul>
   {#if expected.refill.length>refillLimit}<Button variant="outline" size="sm" class="justify-self-center" onclick={()=>refillLimit=99}>Show more</Button>{/if}
  {:else}<p class="label py-4 text-center">Nothing needs refilling now.</p>{/if}
  {:else}{@render waiting(4)}{/if}
 </section>

 <section class="grid gap-3 rounded-2xl border bg-white p-4">
  {@render head(Scale,'Weight you may sell','In the next 30 days, from how each product sells and where the MCX price is going.')}
  {#if expected}{const w=$derived(expected.weights)}
   {#if price}<p class="flex flex-wrap items-center gap-x-2 gap-y-1 rounded-2xl border bg-muted/40 px-3 py-2 text-sm">{#if price.changePct>=2}<TrendingUp class="size-4 shrink-0 text-emerald-700"/><strong>MCX price may go up</strong>{:else if price.changePct<=-2}<TrendingDown class="text-destructive size-4 shrink-0"/><strong>MCX price may come down</strong>{:else}<strong>MCX price may stay about the same</strong>{/if}<span class="tabular-nums"><span class="label">Now</span> {rate(price.nowPaise)}</span><span class="tabular-nums"><span class="label">In 30 days</span> {rate(price.thenPaise)}</span></p>{/if}
   {#if w.rows.length}<p class="text-sm"><span class="label">All products together</span> <strong class="tabular-nums">{grams(w.nextMg)}</strong></p>
    <div class="hidden overflow-x-auto md:block"><Table.Root class="data-table w-full"><thead><tr><th>Product</th><th class="num">Next 30 days</th><th class="num">Last 30 days</th><th class="num">In stock</th><th>Is it enough?</th></tr></thead><tbody>
     {#each w.rows.slice(0,weightLimit) as r (r.id)}<tr><td>{@render product(r.id,r.name,r.code)}</td><td class="num font-semibold tabular-nums">{grams(r.nextMg)}</td><td class="num tabular-nums">{grams(r.lastMg)}</td><td class="num tabular-nums">{grams(r.stockMg)}</td><td>{#if r.stockMg>=r.nextMg}<span class="text-emerald-700">Enough</span>{:else}<span class="text-destructive tabular-nums">{grams(r.nextMg-Math.max(r.stockMg,0))} short</span>{/if}</td></tr>{/each}
    </tbody></Table.Root></div>
    <ul class="grid gap-2 md:hidden">{#each w.rows.slice(0,weightLimit) as r (r.id)}<li class="grid gap-1 rounded-2xl border p-3"><div class="flex items-start justify-between gap-2"><div class="min-w-0">{@render product(r.id,r.name,r.code)}</div><strong class="shrink-0 tabular-nums">{grams(r.nextMg)}</strong></div>
     <div class="flex items-baseline justify-between gap-3 text-sm"><span><span class="label">In stock</span> <span class="tabular-nums">{grams(r.stockMg)}</span></span>{#if r.stockMg>=r.nextMg}<span class="text-emerald-700">Enough</span>{:else}<span class="text-destructive tabular-nums">{grams(r.nextMg-Math.max(r.stockMg,0))} short</span>{/if}</div></li>{/each}</ul>
    {#if w.rows.length>weightLimit}<Button variant="outline" size="sm" class="justify-self-center" onclick={()=>weightLimit=99}>Show more</Button>{/if}
   {:else}<p class="label py-4 text-center">AnnexOne needs a few more weeks of bills before it can tell.</p>{/if}
  {:else}{@render waiting(4)}{/if}
 </section>
</div>

<Dialog.Root bind:open={confirming}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Make {orders.length===1?'this purchase order':'these purchase orders'}?</Dialog.Title><Dialog.Description>One order is made for each supplier. You can change it afterwards under Orders.</Dialog.Description></Dialog.Header>
 <ul class="grid gap-3">{#each orders as o (o.vendorId)}<li class="rounded-2xl border p-3"><p class="font-medium" translate="no">{o.vendor}</p>
  <ul class="label mt-1 grid gap-0.5">{#each o.lines as l,i (i)}<li class="flex justify-between gap-3"><span class="truncate" translate="no">{l.name}{l.touchBps?` · ${percent(l.touchBps)}`:''}</span><span class="tabular-nums">{grams(l.weightMg)}</span></li>{/each}</ul></li>{/each}</ul>
 <div class="flex justify-end gap-2"><Button variant="ghost" disabled={sending} onclick={()=>confirming=false}>Cancel</Button><Button disabled={sending||!orders.length} onclick={order}>{sending?'Saving…':'Make order'}</Button></div>
</Dialog.Content></Dialog.Root>
