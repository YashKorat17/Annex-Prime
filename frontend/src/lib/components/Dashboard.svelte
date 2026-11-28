<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { payState } from '$lib/algorithms';
 import { ArrowRight, FileDown, BellRing, RefreshCw } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { getMCXPrices, refreshMCXExpiries, type MCXPrices } from '$lib/api';
 import Status from './Status.svelte';
 import PriorityBadge from './PriorityBadge.svelte';
 import TableMenu from './TableMenu.svelte';
 import StoryBar from './posts/StoryBar.svelte';
 import { recordMenu } from '$lib/rowmenu';
 import { money, grams, dateLabel, stockTotal, lowList, fineOf, metalStock, amountOf, isImitation, piecesOf, qtyLabel, settingsOf, reminderDue, reminderState, reminderWhen, type ERPRecord, type Company, type Metal, type Reminder } from '$lib/types';
 // records are those of the metal the app works in, plus customers (whose amount and fine shown are that metal's). reminders: Annex Reminder's,
 // for those who see finance (none for the rest).
 let {records, company, metal, reminders=[], canWrite=()=>false}: {records:ERPRecord[];company:Company;metal:Metal;reminders?:Reminder[];canWrite?:(kind:string)=>boolean}=$props();
 // Right-click an invoice or order (long-press on a phone) for its menu: View, Edit, Print, Instant Print, PDF.
 const menu=(r:ERPRecord)=>recordMenu(r,{company,records,metal,writable:canWrite(r.kind)});
 // Each list shows its first 5; Show all opens the rest in place.
 const few=5;
 let all=$state<Record<string,boolean>>({});
 const cap=<T,>(key:string,list:T[])=>all[key]?list:list.slice(0,few);
 let invoices=$derived((records ?? []).filter(x=>x.kind==='invoices'));
 // Sales: issued sales invoices and retail bills (their own table, and retail invoices made before it).
 let sales=$derived((records ?? []).filter(x=>(x.kind==='invoices'||x.kind==='retail')&&x.status!=='draft'&&['sales','retail'].includes(x.type||'sales')));
 let products=$derived((records ?? []).filter(x=>x.kind==='products'));
 let orders=$derived((records ?? []).filter(x=>x.kind==='orders'&&['open','in_progress','ready'].includes(x.status)).sort((a,b)=>(a.dueDate||'9').localeCompare(b.dueDate||'9')));
 // Range groups and products at their minimum or less, the most urgent first.
 let low=$derived(lowList(company,records ?? [],metal));
 let due=$derived((reminders ?? []).filter(reminderDue));
 async function lowPDF(){try{const {exportLowStockPDF}=await import('$lib/pdf');await exportLowStockPDF(company,records ?? [],metal)}catch(e){toast.error((e as Error).message)}}
 // An imitation metal has no fine: its cards show the stock products hold and what customers owe in it instead.
 let imit=$derived(isImitation(settingsOf(company),metal));
 let owedHere=$derived((records ?? []).filter(x=>x.kind==='customers').reduce((s,c)=>s+Math.max(amountOf(c,metal),0),0));
 let fineDue=$derived((records ?? []).filter(x=>x.kind==='customers').reduce((s,c)=>s+Math.max(fineOf(c,metal),0),0));
 // A General business (no gold or silver) reads plain words: Sales, Stock, Customers owe.
 let general=$derived(imit&&metal.toLowerCase()==='general');
 // MCX Silver and Gold nearest-expiry live futures rates for jewellery and bullion businesses.
 let mcx=$state<MCXPrices|null>(null);let mcxBusy=$state(false);let mcxExpBusy=$state(false);let mcxError=$state('');
 async function loadMCX(){mcxBusy=true;mcxError='';try{mcx=(await getMCXPrices()).data}catch(e){mcxError=(e as Error).message}finally{mcxBusy=false}}
 async function reloadMCXExpiries(){mcxExpBusy=true;mcxError='';try{await refreshMCXExpiries();await loadMCX();toast.success('MCX expiries refreshed')}catch(e){mcxError=(e as Error).message;toast.error(mcxError)}finally{mcxExpBusy=false}}
 $effect(()=>{if(!general&&!mcx&&!mcxBusy&&!mcxError)void loadMCX()});
 const mcxInr=(v:string)=>{const n=Number(v);return Number.isFinite(n)?`₹${n.toLocaleString('en-IN',{minimumFractionDigits:2,maximumFractionDigits:2})}`:'--'};
 let stats=$derived([
  {label:general?'Sales':`${metal} sales`,value:money(sales.reduce((s,x)=>s+(x.amountPaise ?? 0),0)),sub:`${sales.length} issued sales invoices`,href:'/invoices'},
  {label:'Outstanding',value:money(sales.reduce((s,x)=>s+(x.amountPaise ?? 0)-(x.paidPaise ?? 0),0)),sub:`${sales.filter(x=>(x.paidPaise ?? 0)<(x.amountPaise ?? 0)).length} invoices awaiting payment`,href:'/invoices'},
  ...(imit?[{label:general?'Stock':`${metal} stock`,value:qtyLabel(products.reduce((s,p)=>s+stockTotal(p),0),products.reduce((s,p)=>s+piecesOf(p.stocks ?? []),0)),sub:`${products.length} products`,href:'/products'},
   {label:general?'Customers owe':`Customers owe in ${metal.toLowerCase()}`,value:money(owedHere),sub:'Closing amount receivable from customers',href:'/customers'}]
  :[{label:`Fine ${metal.toLowerCase()} in metal stock`,value:grams(metalStock(company,metal)),sub:`Products hold ${grams(products.reduce((s,p)=>s+stockTotal(p),0))} of ${metal.toLowerCase()}`,href:'/metal-stock'},
   {label:`Fine ${metal.toLowerCase()} customers owe`,value:grams(fineDue),sub:'Closing fine receivable from customers',href:'/customers'}]),
 ]);
</script>
<!-- Stories of the company and its customers and suppliers on AnnexOne (posts.svelte.ts). -->
<StoryBar canPost={canWrite('posts')}/>
{#snippet more(key:string,total:number)}{#if total>few}<Button variant="ghost" class="label h-auto w-full rounded-none border-t px-4 py-2 font-normal hover:text-black" onclick={()=>all[key]=!all[key]}>{all[key]?'Show fewer':`Show all ${total}`}</Button>{/if}{/snippet}
<!-- Four tiles a row only from 1280px: beside the sidebar at 1024 a lakh or crore amount did not fit a quarter of the page. A
     figure wider than its tile still breaks onto a second line rather than running over the next tile. -->
<div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
 {#each stats as s}<a href={s.href} class="min-w-0 rounded-lg border p-4 hover:bg-muted"><div class="label">{s.label}</div><div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{s.value}</div><div class="label mt-1">{s.sub}</div></a>{/each}
</div>
{#if !general}
<section class="mt-6 rounded-lg border p-4">
 <div class="flex flex-wrap items-center justify-between gap-2 border-b pb-3">
  <div><h2 class="font-semibold">MCX Futures — Nearest Expiry</h2><p class="label">Live Silver and Gold futures from Moneycontrol, both a kilogram; expiry dates refresh automatically when contracts roll over.</p></div>
  <div class="flex shrink-0 gap-2">
   <Button variant="outline" size="sm" disabled={mcxBusy||mcxExpBusy} onclick={reloadMCXExpiries}>{mcxExpBusy?'Refreshing expiries…':'Re-fetch Expiries'}</Button>
   <Button variant="outline" size="sm" disabled={mcxBusy||mcxExpBusy} onclick={loadMCX}><RefreshCw data-icon="inline-start" class={mcxBusy?'animate-spin':''}/>Refresh</Button>
  </div>
 </div>
 {#if mcxError}<p class="mt-3 text-sm text-red-700">{mcxError}</p>
 {:else if !mcx}<p class="label mt-3">Loading MCX live prices…</p>
 {:else}<div class="mt-3 grid gap-4 sm:grid-cols-2">
  {#each [{name:'Silver',q:mcx.silver,dot:'silver'},{name:'Gold',q:mcx.gold,dot:'gold'}] as {name,q,dot} (name)}
   {@const chg=Number(q.change)}
   <div class="min-w-0 rounded-lg border p-3.5">
    <div class="flex items-center justify-between gap-2"><span class="flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wide"><span class={['metal-dot',dot]}></span>{name} (MCX)</span><span class="label text-xs">Expiry: <strong class="text-black">{q.expiry}</strong></span></div>
    <div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{mcxInr(q.lastPrice)}</div>
    <div class="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs">
     <span class={chg>0?'text-green-700':chg<0?'text-red-700':'label'}>{chg>0?'+':''}{q.change} ({q.perChange}%)</span>
     <span class="label">{q.quoteUnit&&q.quoteUnit!=='1 kg'?`a kg (MCX quotes ${q.quoteUnit})`:'a kg'}</span>
     {#if q.lastupdTime}<span class="label">Updated: {q.lastupdTime}</span>{/if}
    </div>
   </div>
  {/each}
 </div>{/if}
</section>
{/if}
<div class="mt-6 grid gap-6 lg:grid-cols-[2fr_1fr]">
 <div class="grid content-start gap-6">
  <section class="min-w-0 rounded-lg border">
   <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="font-semibold">Recent invoices</h2><Button variant="ghost" size="sm" href="/invoices">View all<ArrowRight data-icon="inline-end"/></Button></div>
   <TableMenu rows={invoices.slice(0,few)} {menu} class="overflow-x-auto px-2"><Table.Root class="data-table w-full"><thead><tr><th>Invoice</th><th>Customer</th><th class="num">Amount</th><th>Status</th></tr></thead><tbody>
    {#each invoices.slice(0,few) as inv,i}<tr data-menu={i}><td><a class="font-medium hover:underline" href={`/invoices/${inv.id}`}>{inv.code}</a><div class="label">{dateLabel(inv.date)}</div></td><td>{inv.customerName}</td><td class="num">{money(inv.amountPaise)}</td><td><Status value={payState(inv,records)}/></td></tr>{:else}<tr><td colspan="4" class="label">No invoices yet.</td></tr>{/each}
   </tbody></Table.Root></TableMenu>
  </section>
  {#if due.length}<section class="min-w-0 rounded-lg border">
   <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="flex items-center gap-2 font-semibold"><BellRing class="size-4"/>Reminders due</h2><Button variant="ghost" size="sm" href="/reminders">Annex Reminder<ArrowRight data-icon="inline-end"/></Button></div>
   <ul>{#each cap('reminders',due) as r (r.id)}<li><a href="/reminders" class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.title}</span><span class={['label',reminderState(r)==='overdue'&&'text-red-700']}>{reminderWhen(r)} · {dateLabel(r.dueDate)}</span></span><span class="num text-sm">{r.amountPaise?money(r.amountPaise):''}</span></a></li>{/each}</ul>
   {@render more('reminders',due.length)}
  </section>{/if}
 </div>
 <div class="grid content-start gap-6">
  <section class="min-w-0 rounded-lg border">
   <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="font-semibold">Orders due</h2><Button variant="ghost" size="sm" href="/orders">All<ArrowRight data-icon="inline-end"/></Button></div>
   <TableMenu rows={cap('orders',orders)} {menu}><ul>{#each cap('orders',orders) as o,i (o.id)}<li data-menu={i}><a href={`/orders/${o.id}`} class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{o.customerName}</span><span class="label">{o.code}{o.dueDate?` · due ${dateLabel(o.dueDate)}`:''}</span></span><Status value={o.status}/></a></li>{:else}<li class="label px-4 py-3">No open orders.</li>{/each}</ul></TableMenu>
   {@render more('orders',orders.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="flex items-start justify-between gap-2 border-b px-4 py-3"><div><h2 class="font-semibold">Low stock</h2><p class="label">Products at or below their minimum in a group or on their own, the most urgent first.</p></div><span class="flex shrink-0 gap-1"><Button variant="ghost" size="sm" disabled={!low.length} onclick={lowPDF}><FileDown data-icon="inline-start"/>PDF</Button><Button variant="ghost" size="sm" href="/products?tab=low" title="Low stock with AI priorities and ordering">All<ArrowRight data-icon="inline-end"/></Button></span></div>
   <ul>{#each cap('low',low) as r (r.key)}<li><a href={r.href} class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.name}</span><span class="label">{r.label}</span></span><span class="flex shrink-0 flex-col items-end gap-1"><PriorityBadge held={r.held} min={r.min}/><span class="num text-xs">{grams(r.held)} of {grams(r.min)}</span></span></a></li>{:else}<li class="label px-4 py-3">All stock is above its minimum.</li>{/each}</ul>
   {@render more('low',low.length)}
  </section>
 </div>
</div>
