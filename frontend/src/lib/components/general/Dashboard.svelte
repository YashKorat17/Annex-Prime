<script module lang="ts">
 // Overview's last reply by company and metal, for this visit alone: coming back to Overview shows it at once while it is
 // asked for again behind it (v1.84).
 // One person's: the next one to sign in on this tab starts with none of them.
 const kept=new Map<string,unknown>();let keptFor='';
</script>
<script lang="ts">
 import { untrack } from 'svelte';
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { payState } from '$lib/algorithms';
 import { ArrowRight, FileDown, BellRing, RefreshCw } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { keepHomeMetal } from '$lib/early';
 import { api, getMCXPrices, type MCXPrices } from '$lib/api';
 import McxTiles from '../commodities/McxTiles.svelte';
 import Status from './Status.svelte';
 import PriorityBadge from './PriorityBadge.svelte';
 import TableMenu from './TableMenu.svelte';

 import { recordMenu, type RecordMenu } from '$lib/rowmenu';
 import { normalize, money, grams, dateLabel, lowList, metalStock, isImitation, qtyLabel, settingsOf, reminderDue, reminderState, reminderWhen, type ERPRecord, type Company, type Metal, type Reminder } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 import { withPDF } from '$lib/waiting.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // records are those of the metal the app works in, plus customers (whose amount and fine shown are that metal's). reminders: Annex Reminder's,
 // for those who see finance (none for the rest). store: to load the whole product list on demand for the low-stock PDF.
 let {store, records, company, who, metal, reminders=[], canWrite=()=>false, liveRate=false, stamp=0, papers}: {store:WorkspaceStore;records:ERPRecord[];company:Company;who:string;metal:Metal;reminders?:Reminder[];canWrite?:(kind:string)=>boolean;liveRate?:boolean;stamp?:number;papers:RecordMenu['papers']}=$props();
 // v1.68: the figures, the latest invoices and the open orders come from the server (/overview), worked out from the lists it
 // holds, so the first page after sign-in downloads no whole list. v2.16: only the products that are low come (name, minimum and
 // stock), not every product, so a big company's dashboard stays small; the same lowList draws them here. Asked again when the
 // metal changes or records change elsewhere (stamp). The low-stock PDF needs every product, so it loads them on demand (lowPDF).
 type Overview={sales?:{amountPaise:number;count:number;duePaise:number;unpaid:number};customers?:{owedPaise:number;fineDueMg:number;count:number};products?:{count:number;weightMg:number;pieces:number;list:ERPRecord[]};invoices?:ERPRecord[];invoiceCount?:number;orders?:{count:number;list:ERPRecord[]}};
 // The figures read last stand from the first paint (a page come back to is as tall as it was, and scrolls back to its place).
 let ov=$state<Overview|null>(untrack(()=>keptFor===`${company.id}/${who}`?(kept.get(`${company.id}|${metal}`) as Overview|undefined)??null:null));let ovError=$state('');
 // Until the first reply the page shows grey bars, never a zero that reads as a real figure.
 let loading=$derived(!ov&&!ovError);
 // By the company's ID, not the company: that object is replaced by every load, which would ask again each time.
 let place=$derived(`${company.id}|${metal}`);
 $effect(()=>{const m=metal,at=place;if(keptFor!==`${company.id}/${who}`){kept.clear();keptFor=`${company.id}/${who}`}void stamp;let gone=false;untrack(()=>{ov=(kept.get(at) as Overview|undefined)??null;ovError=''});
  api<{data:Overview}>(`/overview?metal=${encodeURIComponent(m)}`).then(r=>{kept.set(at,r.data);keepHomeMetal(m);if(!gone){ov=r.data;ovError=''}}).catch(e=>{if(!gone)ovError=(e as Error).message});return()=>{gone=true}});
 // Right-click an invoice or order (long-press on a phone) for its menu: View, Edit, Print, Instant Print, PDF.
 const menu=(r:ERPRecord)=>recordMenu(r,{company,papers,metal,writable:canWrite(r.kind)});
 // Each list shows its first 5; Show all opens the rest in place.
 const few=5;
 const memory=pageMemory<{all:Record<string,boolean>}>('overview');
 let all=$state<Record<string,boolean>>({...memory.was?.all});
 $effect(()=>memory.keep({all:{...all}}));
 const cap=<T,>(key:string,list:T[])=>all[key]?list:list.slice(0,few);
 let invoices=$derived((ov?.invoices??[]).map(normalize));
 // Sales: issued sales invoices and retail bills (their own table, and retail invoices made before it).
 let products=$derived((ov?.products?.list??[]).map(normalize));
 let orders=$derived((ov?.orders?.list??[]).map(normalize));let orderCount=$derived(ov?.orders?.count??0);
 // Range groups and products at their minimum or less, the most urgent first. The server sends only the low products, so this
 // lists exactly what is low; lowList's per-product test gives the same rows as it would over every product.
 let low=$derived(lowList(company,products,metal));
 let due=$derived((reminders ?? []).filter(reminderDue));
 // The PDF shows each group as "3 of 12 products low", so it needs every product, not only the low ones: load the whole list
 // once (kept from then on), then draw it from the metal's records.
 async function lowPDF(){try{await store.need(['products']);await withPDF('low-stock',pdf=>pdf.exportLowStockPDF(company,store.view,metal))}catch(e){toast.error((e as Error).message)}}
 // An imitation metal has no fine: its cards show the stock products hold and what customers owe in it instead.
 let imit=$derived(isImitation(settingsOf(company),metal));
 let owedHere=$derived(ov?.customers?.owedPaise??0);
 let fineDue=$derived(ov?.customers?.fineDueMg??0);
 // A General business (no gold or silver) reads plain words: Sales, Stock, Customers owe.
 let general=$derived(imit&&metal.toLowerCase()==='general');
 // MCX Silver and Gold live futures rates (the contract root set as default) for jewellery and bullion businesses.
 let mcx=$state<MCXPrices|null>(null);let mcxBusy=$state(false);let mcxError=$state('');
 async function loadMCX(){mcxBusy=true;mcxError='';try{mcx=(await getMCXPrices()).data}catch(e){mcxError=(e as Error).message}finally{mcxBusy=false}}
 $effect(()=>{if(liveRate&&!general&&!mcx&&!mcxBusy&&!mcxError)void loadMCX()});
 let stats=$derived([
  {label:general?'Sales':`${metal} sales`,value:money(ov?.sales?.amountPaise??0),sub:`${ov?.sales?.count??0} issued sales invoices`,href:'/invoices'},
  {label:'Outstanding',value:money(ov?.sales?.duePaise??0),sub:`${ov?.sales?.unpaid??0} invoices awaiting payment`,href:'/invoices'},
  ...(imit?[{label:general?'Stock':`${metal} stock`,value:qtyLabel(ov?.products?.weightMg??0,ov?.products?.pieces??0),sub:`${ov?.products?.count??0} products`,href:'/products'},
   {label:general?'Customers owe':`Customers owe in ${metal.toLowerCase()}`,value:money(owedHere),sub:'Closing amount receivable from customers',href:'/customers'}]
  :[{label:`Fine ${metal.toLowerCase()} in metal stock`,value:grams(metalStock(company,metal)),sub:`Products hold ${grams(ov?.products?.weightMg??0)} of ${metal.toLowerCase()}`,href:'/metal-stock'},
   {label:`Fine ${metal.toLowerCase()} customers owe`,value:grams(fineDue),sub:'Closing fine receivable from customers',href:'/customers'}]),
 ]);
</script>

{#snippet more(key:string,total:number)}{#if total>few}<Button variant="ghost" class="label h-auto w-full rounded-none border-t px-4 py-2 font-normal hover:text-black" onclick={()=>all[key]=!all[key]}>{all[key]?'Show fewer':`Show all ${total}`}</Button>{/if}{/snippet}
<!-- Four tiles a row only from 1280px: beside the sidebar at 1024 a lakh or crore amount did not fit a quarter of the page. A
     figure wider than its tile still breaks onto a second line rather than running over the next tile. -->
{#if ovError&&!ov}<p class="mb-4 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2 text-sm text-destructive" role="alert">{ovError}</p>{/if}
<div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4" aria-busy={loading}>
 {#each stats as s,i (i)}<a href={s.href} class="rise lift min-w-0 rounded-lg bg-muted p-4 hover:bg-accent sm:p-5" style:--n={i}><div class="label">{s.label}</div>{#if loading}<Skeleton class="mt-2 h-7 w-3/5"/><Skeleton class="mt-2.5 h-4 w-4/5"/>{:else}<div {@attach fit} class="come mt-1 text-2xl font-semibold tracking-tight tabular-nums [overflow-wrap:anywhere]">{s.value}</div><div class="come label mt-1">{s.sub}</div>{/if}</a>{/each}
</div>
{#if liveRate&&!general}
<!-- The expiry dates are the same for every company: AnnexOne fetches them by itself and root manages them on the master
     console, so there is no button here to fetch them again. -->
<section class="mt-6 rounded-lg border p-4">
 <div class="flex flex-wrap items-center justify-between gap-2 border-b pb-3">
  <div><h2 class="font-semibold">MCX Futures</h2><p class="label">Live Gold futures a 10 grams and Silver a kilogram, as MCX quotes them, from Moneycontrol; the expiry is the same for every business and rolls over by itself. Press Alt+R on any page for these rates.</p></div>
  <Button variant="outline" size="sm" class="shrink-0" disabled={mcxBusy} onclick={loadMCX}><RefreshCw data-icon="inline-start" class={mcxBusy?'animate-spin':''}/>Refresh</Button>
 </div>
 {#if mcxError}<p class="mt-3 text-sm text-red-700">{mcxError}</p>
 {:else if !mcx}<p class="label mt-3">Loading MCX live prices…</p>
 {:else}<div class="mt-3"><McxTiles {mcx}/></div>{/if}
</section>
{/if}
<div class="mt-6 grid gap-6 lg:grid-cols-[2fr_1fr]">
 <div class="grid content-start gap-6">
  <section class="min-w-0 overflow-hidden rounded-lg border">
   <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="font-semibold">Recent invoices</h2><Button variant="ghost" size="sm" href="/invoices">View all<ArrowRight data-icon="inline-end"/></Button></div>
   <TableMenu rows={invoices.slice(0,few)} {menu} class="overflow-x-auto px-2"><Table.Root class="data-table w-full"><thead><tr><th>Invoice</th><th>Customer</th><th class="num">Amount</th><th>Status</th></tr></thead><tbody>
    {#each invoices.slice(0,few) as inv,i}<tr data-menu={i}><td><a class="font-medium hover:underline" href={`/invoices/${inv.id}`}>{inv.code}</a><div class="label">{dateLabel(inv.date)}</div></td><td>{inv.customerName}</td><td class="num">{money(inv.amountPaise)}</td><td><Status value={inv.payState??payState(inv,records)}/></td></tr>{:else}{#if loading}{#each {length:few} as _,i (i)}<tr><td colspan="4"><Skeleton class="h-5 w-full"/></td></tr>{/each}{:else}<tr><td colspan="4" class="label">No invoices yet.</td></tr>{/if}{/each}
   </tbody></Table.Root></TableMenu>
  </section>
  {#if due.length}<section class="min-w-0 overflow-hidden rounded-lg border">
   <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="flex items-center gap-2 font-semibold"><BellRing class="size-4"/>Reminders due</h2><Button variant="ghost" size="sm" href="/reminders">Annex Reminder<ArrowRight data-icon="inline-end"/></Button></div>
   <ul>{#each cap('reminders',due) as r (r.id)}<li><a href="/reminders" class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.title}</span><span class={['label',reminderState(r)==='overdue'&&'text-red-700']}>{reminderWhen(r)} · {dateLabel(r.dueDate)}</span></span><span class="num text-sm">{r.amountPaise?money(r.amountPaise):''}</span></a></li>{/each}</ul>
   {@render more('reminders',due.length)}
  </section>{/if}
 </div>
 <div class="grid content-start gap-6">
  <section class="min-w-0 overflow-hidden rounded-lg border">
   <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="font-semibold">Orders due</h2><Button variant="ghost" size="sm" href="/orders">All<ArrowRight data-icon="inline-end"/></Button></div>
   <TableMenu rows={orders} {menu}><ul>{#each orders as o,i (o.id)}<li data-menu={i}><a href={`/orders/${o.id}`} class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{o.customerName}</span><span class="label">{o.code}{o.dueDate?` · due ${dateLabel(o.dueDate)}`:''}</span></span><Status value={o.status}/></a></li>{:else}<li class="label px-4 py-3">{#if loading}<Skeleton class="h-5 w-full"/>{:else}No open orders.{/if}</li>{/each}</ul></TableMenu>
   {#if orderCount>orders.length}<a href="/orders" class="label block border-t px-4 py-2 text-center hover:text-black">All {orderCount} open orders</a>{/if}
  </section>
  <section class="min-w-0 overflow-hidden rounded-lg border">
   <div class="flex items-start justify-between gap-2 border-b px-4 py-3"><div><h2 class="font-semibold">Low stock</h2><p class="label">Products at or below their minimum in a group or on their own, the most urgent first.</p></div><span class="flex shrink-0 gap-1"><Button variant="ghost" size="sm" disabled={!low.length} onclick={lowPDF}><FileDown data-icon="inline-start"/>PDF</Button><Button variant="ghost" size="sm" href="/products?tab=low" title="Low stock with AI priorities and ordering">All<ArrowRight data-icon="inline-end"/></Button></span></div>
   <ul>{#each cap('low',low) as r (r.key)}<li><a href={r.href} class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.name}</span><span class="label">{r.label}</span></span><span class="flex shrink-0 flex-col items-end gap-1"><PriorityBadge held={r.held} min={r.min}/><span class="num text-xs">{grams(r.held)} of {grams(r.min)}</span></span></a></li>{:else}<li class="label px-4 py-3">{#if loading}<Skeleton class="h-5 w-full"/>{:else}All stock is above its minimum.{/if}</li>{/each}</ul>
   {@render more('low',low.length)}
  </section>
 </div>
</div>
