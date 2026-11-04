<script lang="ts">
 import { ArrowRight, FileDown } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import Status from './Status.svelte';
 import { money, grams, dateLabel, stockTotal, lowStock, kindPath, fineOf, metalStock, amountOf, isImitation, piecesOf, qtyLabel, settingsOf, type ERPRecord, type Company, type Metal } from '$lib/types';
 // records are those of the metal the app works in, plus customers (whose amount and fine shown are that metal's).
 let {records, company, metal}: {records:ERPRecord[];company:Company;metal:Metal}=$props();
 let invoices=$derived(records.filter(x=>x.kind==='invoices'));
 let sales=$derived(invoices.filter(x=>x.status!=='draft'&&['sales','retail'].includes(x.type||'sales')));
 let products=$derived(records.filter(x=>x.kind==='products'));
 let orders=$derived(records.filter(x=>x.kind==='orders'&&['open','in_progress','ready'].includes(x.status)).sort((a,b)=>(a.dueDate||'9').localeCompare(b.dueDate||'9')));
 let low=$derived(lowStock(products));
 async function lowPDF(){try{const {exportLowStockPDF}=await import('$lib/pdf');await exportLowStockPDF(company,records,metal)}catch(e){toast.error((e as Error).message)}}
 // An imitation metal has no fine: its cards show the stock products hold and what customers owe in it instead.
 let imit=$derived(isImitation(settingsOf(company),metal));
 let owedHere=$derived(records.filter(x=>x.kind==='customers').reduce((s,c)=>s+Math.max(amountOf(c,metal),0),0));
 let fineDue=$derived(records.filter(x=>x.kind==='customers').reduce((s,c)=>s+Math.max(fineOf(c,metal),0),0));
 let stats=$derived([
  {label:`${metal} sales`,value:money(sales.reduce((s,x)=>s+x.amountPaise,0)),sub:`${sales.length} issued sales invoices`,href:'/invoices'},
  {label:'Outstanding',value:money(sales.reduce((s,x)=>s+x.amountPaise-x.paidPaise,0)),sub:`${sales.filter(x=>x.paidPaise<x.amountPaise).length} invoices awaiting payment`,href:'/invoices'},
  ...(imit?[{label:`${metal} stock`,value:qtyLabel(products.reduce((s,p)=>s+stockTotal(p),0),products.reduce((s,p)=>s+piecesOf(p.stocks),0)),sub:`${products.length} products`,href:'/products'},
   {label:`Customers owe in ${metal.toLowerCase()}`,value:money(owedHere),sub:'Closing amount receivable from customers',href:'/customers'}]
  :[{label:`Fine ${metal.toLowerCase()} in metal stock`,value:grams(metalStock(company,metal)),sub:`Products hold ${grams(products.reduce((s,p)=>s+stockTotal(p),0))} of ${metal.toLowerCase()}`,href:'/metal-stock'},
   {label:`Fine ${metal.toLowerCase()} customers owe`,value:grams(fineDue),sub:'Closing fine receivable from customers',href:'/customers'}]),
 ]);
</script>
<div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
 {#each stats as s}<a href={s.href} class="rounded-lg border p-4 hover:bg-muted"><div class="label">{s.label}</div><div class="mt-1 text-2xl font-semibold tabular-nums">{s.value}</div><div class="label mt-1">{s.sub}</div></a>{/each}
</div>
<div class="mt-6 grid gap-6 lg:grid-cols-[2fr_1fr]">
 <section class="min-w-0 rounded-lg border">
  <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="font-semibold">Recent invoices</h2><Button variant="ghost" size="sm" href="/invoices">View all<ArrowRight data-icon="inline-end"/></Button></div>
  <div class="overflow-x-auto px-2"><table class="data-table w-full"><thead><tr><th>Invoice</th><th>Customer</th><th class="num">Amount</th><th>Status</th></tr></thead><tbody>
   {#each invoices.slice(0,6) as inv}<tr><td><a class="font-medium hover:underline" href={`/invoices/${inv.id}`}>{inv.code}</a><div class="label">{dateLabel(inv.date)}</div></td><td>{inv.customerName}</td><td class="num">{money(inv.amountPaise)}</td><td><Status value={inv.status}/></td></tr>{:else}<tr><td colspan="4" class="label">No invoices yet.</td></tr>{/each}
  </tbody></table></div>
 </section>
 <div class="grid content-start gap-6">
  <section class="min-w-0 rounded-lg border">
   <div class="flex items-center justify-between border-b px-4 py-3"><h2 class="font-semibold">Orders due</h2><Button variant="ghost" size="sm" href="/orders">All<ArrowRight data-icon="inline-end"/></Button></div>
   <ul>{#each orders.slice(0,5) as o (o.id)}<li><a href={`/orders/${o.id}`} class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{o.customerName}</span><span class="label">{o.code}{o.dueDate?` · due ${dateLabel(o.dueDate)}`:''}</span></span><Status value={o.status}/></a></li>{:else}<li class="label px-4 py-3">No open orders.</li>{/each}</ul>
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="flex items-start justify-between gap-2 border-b px-4 py-3"><div><h2 class="font-semibold">Low stock</h2><p class="label">Products and their stock groups at or below their minimum.</p></div><Button variant="ghost" size="sm" disabled={!low.length} onclick={lowPDF}><FileDown data-icon="inline-start"/>PDF</Button></div>
   <ul>{#each low as r (r.key)}<li><a href={`/${kindPath('products')}/${r.product.id}`} class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0 hover:bg-muted"><span class="min-w-0"><span class="block font-medium">{r.product.name}</span><span class="label">{r.label}</span></span><span class="num text-xs">{grams(r.held)} of {grams(r.min)}</span></a></li>{:else}<li class="label px-4 py-3">All stock is above its minimum.</li>{/each}</ul>
  </section>
 </div>
</div>
