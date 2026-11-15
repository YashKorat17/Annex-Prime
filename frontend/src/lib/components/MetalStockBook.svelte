<script lang="ts">
 import { ArrowDownToLine, ArrowUpFromLine, ClipboardCheck, Eye, Pencil, Trash2, Printer, Plus, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import TableMenu from './TableMenu.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import { Input } from '$lib/components/ui/input';
 import { buildMetalStatement } from '$lib/statement';
 import { grams, signedGrams, dateLabel, today, metalStock, canEdit, canDelete, editLock, deleteLock, type Company, type ERPRecord, type Metal } from '$lib/types';
 // Metal stock (/metal-stock) as one canvas: what is in stock, then two tables side by side — stock added (green) and stock
 // deducted (red), each with its own total — and the stock checks under them, which weigh and move nothing. rows are the
 // entries the page's search leaves; From and To narrow both tables. Opening and closing count every entry, search or not.
 let {company, records, rows, metal, writable, remove, menu=()=>[]}:{company:Company;records:ERPRecord[];rows:ERPRecord[];metal:Metal;writable:boolean;remove:(r:ERPRecord)=>void;menu?:(r:ERPRecord)=>MenuList}=$props();
 // Right-click an entry (long-press on a phone) for its menu: each row is marked with its place in rows.
 let at=$derived(new Map(rows.map((x,i)=>[x.id,i])));
 let from=$state('');let to=$state('');
 const step=25;
 let showIn=$state(step);let showOut=$state(step);
 const dayOf=(r:ERPRecord)=>r.date;
 // Newest first, as entered on the same day.
 let ranged=$derived(rows.filter(r=>(!from||dayOf(r)>=from)&&(!to||dayOf(r)<=to)).sort((a,b)=>dayOf(b).localeCompare(dayOf(a))));
 let added=$derived(ranged.filter(r=>r.direction==='in'));
 let deducted=$derived(ranged.filter(r=>r.direction==='out'));
 let checks=$derived(ranged.filter(r=>r.direction==='check'));
 const total=(list:ERPRecord[])=>list.reduce((s,r)=>s+r.weightMg,0);
 let inMg=$derived(total(added));let outMg=$derived(total(deducted));
 // Opening and closing of the chosen dates, over every entry of the metal (a wrong range shows none).
 let book=$derived.by(()=>{if(!from&&!to)return null;try{return buildMetalStatement(records,metal,{from,to})}catch{return null}});
 // How the added and deducted weights compare, for the bar under the totals.
 let inShare=$derived(inMg+outMg?Math.round(inMg*1000/(inMg+outMg))/10:50);
 const source=(r:ERPRecord)=>r.paymentId?`Fine payment · ${r.customerName}`:'By hand';
 const view=(r:ERPRecord)=>`/metal-stock/${r.id}`;
 function clearDates(){from='';to='';showIn=step;showOut=step}
</script>

{#snippet actions(r:ERPRecord)}
 <div class="flex justify-end gap-0.5">
  <Button variant="ghost" size="icon-sm" href={view(r)} aria-label={`View ${r.code}`} title="View"><Eye/></Button>
  {#if writable&&canEdit(r)}<Button variant="ghost" size="icon-sm" href={`${view(r)}/edit`} aria-label={`Edit ${r.code}`} title="Edit"><Pencil/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be edited`} title={writable?editLock(r):'Your role cannot edit'}><Pencil/></Button>{/if}
  {#if writable&&canDelete(r)}<Button variant="ghost" size="icon-sm" aria-label={`Delete ${r.code}`} title="Delete" onclick={()=>remove(r)}><Trash2/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be deleted`} title={writable?deleteLock(r):'Your role cannot delete'}><Trash2/></Button>{/if}
  <Button variant="ghost" size="icon-sm" href={`${view(r)}?print=1`} aria-label={`Print ${r.code}`} title="Print"><Printer/></Button>
 </div>
{/snippet}

<!-- One side of the book: green for stock added, red for stock deducted. -->
{#snippet side(title:string,tone:'in'|'out',list:ERPRecord[],shown:number,more:()=>void)}
 {@const green=tone==='in'}{@const sum=total(list)}
 <section class={['flex min-w-0 flex-col overflow-hidden rounded-xl border-2 bg-white print:break-inside-avoid',green?'border-emerald-300':'border-red-300']} aria-label={title}>
  <header class={['flex flex-wrap items-center justify-between gap-2 px-4 py-3',green?'bg-emerald-600 text-white':'bg-red-600 text-white']}>
   <h3 class="flex items-center gap-2 text-base font-semibold">{#if green}<ArrowDownToLine class="size-5"/>{:else}<ArrowUpFromLine class="size-5"/>{/if}{title}</h3>
   <div class="text-right"><div class="text-lg font-semibold tabular-nums">{green?'+':'−'}{grams(sum)}</div><div class="text-xs opacity-90">{list.length} entr{list.length===1?'y':'ies'}</div></div>
  </header>
  {#if list.length}
   <div class="overflow-x-auto">
    <table class="data-table w-full">
     <thead class={green?'bg-emerald-50':'bg-red-50'}><tr><th class="w-28">Date</th><th>Entry</th><th class="num">Fine weight</th><th class="no-print text-right">Actions</th></tr></thead>
     <tbody>
      {#each list.slice(0,shown) as r (r.id)}<tr data-menu={at.get(r.id)}>
       <td class="whitespace-nowrap">{dateLabel(dayOf(r))}</td>
       <td class="min-w-40"><a class="font-medium hover:underline" href={view(r)}>{r.name||r.code}</a><div class="label">{r.code}{r.purity?` · ${r.purity}`:''} · {source(r)}</div></td>
       <td class={['num font-semibold whitespace-nowrap',green?'text-emerald-700':'text-red-700']}>{green?'+':'−'}{grams(r.weightMg)}</td>
       <td class="no-print">{@render actions(r)}</td>
      </tr>{/each}
     </tbody>
     <tfoot><tr class={['font-semibold',green?'bg-emerald-50 text-emerald-800':'bg-red-50 text-red-800']}><td colspan="2">Total {green?'added':'deducted'}{list.length>shown?` (all ${list.length})`:''}</td><td class="num whitespace-nowrap">{green?'+':'−'}{grams(sum)}</td><td class="no-print"></td></tr></tfoot>
    </table>
   </div>
   {#if list.length>shown}<div class="no-print border-t p-2 text-center"><Button variant="ghost" size="sm" onclick={more}>Show {Math.min(step,list.length-shown)} more of {list.length-shown}</Button></div>{/if}
  {:else}
   <div class={['grid flex-1 place-items-center gap-2 px-4 py-10 text-center',green?'text-emerald-700':'text-red-700']}>
    {#if green}<ArrowDownToLine class="size-6 opacity-60"/>{:else}<ArrowUpFromLine class="size-6 opacity-60"/>{/if}
    <p class="text-sm">{from||to?'Nothing in these dates.':green?'No stock added yet.':'No stock deducted yet.'}</p>
    {#if writable&&!from&&!to}<Button size="sm" variant="outline" href={`/metal-stock/new${green?'':'?out'}`}><Plus data-icon="inline-start"/>{green?'Add stock':'Deduct stock'}</Button>{/if}
   </div>
  {/if}
 </section>
{/snippet}

<TableMenu {rows} {menu} class="mt-4 grid gap-4">
 <!-- The canvas head: stock in hand, what was added and deducted, and the dates they cover. -->
 <div class="rounded-xl border bg-white p-4 sm:p-5">
  <div class="grid gap-4 lg:grid-cols-[1.2fr_2fr]">
   <div>
    <div class="label flex items-center gap-1.5"><span class={['metal-dot',metal.toLowerCase()]}></span>Fine {metal.toLowerCase()} in stock</div>
    <div class="mt-1 text-3xl font-semibold tabular-nums">{grams(metalStock(company,metal))}</div>
    <p class="label mt-1">Fine payments received add to it and fine paid out deducts from it. Stock checks weigh it and move nothing.</p>
   </div>
   <div class="grid gap-3">
    <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
     <div class="rounded-lg border border-emerald-200 bg-emerald-50 p-3"><div class="text-xs font-medium text-emerald-800">Added</div><div class="text-lg font-semibold text-emerald-700 tabular-nums">+{grams(inMg)}</div><div class="label">{added.length} entr{added.length===1?'y':'ies'}</div></div>
     <div class="rounded-lg border border-red-200 bg-red-50 p-3"><div class="text-xs font-medium text-red-800">Deducted</div><div class="text-lg font-semibold text-red-700 tabular-nums">−{grams(outMg)}</div><div class="label">{deducted.length} entr{deducted.length===1?'y':'ies'}</div></div>
     <div class="col-span-2 rounded-lg border p-3 sm:col-span-1"><div class="text-xs font-medium">Net {from||to?'in these dates':'of all entries'}</div><div class={['text-lg font-semibold tabular-nums',inMg-outMg>0?'text-emerald-700':inMg-outMg<0?'text-red-700':'']}>{signedGrams(inMg-outMg)}</div><div class="label">{book?`Opening ${grams(book.openingMg)} → closing ${grams(book.closingMg)}`:'Added − deducted'}</div></div>
    </div>
    <!-- Added against deducted, as one bar. -->
    <div class="flex h-2.5 overflow-hidden rounded-full bg-muted" role="img" aria-label={`Added ${grams(inMg)}, deducted ${grams(outMg)}`}>{#if inMg+outMg}<div class="h-full bg-emerald-500" style:width={`${inShare}%`}></div><div class="h-full bg-red-500" style:width={`${100-inShare}%`}></div>{/if}</div>
   </div>
  </div>
  <div class="no-print mt-4 flex flex-wrap items-end gap-3 border-t pt-4">
   <label class="grid gap-1.5"><span class="label">From</span><Input type="date" bind:value={from} max={to||today()} oninput={()=>{showIn=step;showOut=step}}/></label>
   <label class="grid gap-1.5"><span class="label">To</span><Input type="date" bind:value={to} min={from||undefined} oninput={()=>{showIn=step;showOut=step}}/></label>
   {#if from||to}<Button variant="ghost" onclick={clearDates}><X data-icon="inline-start"/>All dates</Button>{/if}
   {#if writable}<span class="ml-auto flex flex-wrap gap-2"><Button variant="outline" class="border-emerald-300 text-emerald-700 hover:bg-emerald-50" href="/metal-stock/new"><ArrowDownToLine data-icon="inline-start"/>Add stock</Button><Button variant="outline" class="border-red-300 text-red-700 hover:bg-red-50" href="/metal-stock/new?out"><ArrowUpFromLine data-icon="inline-start"/>Deduct stock</Button></span>{/if}
  </div>
  {#if from||to}<p class="label mt-2 hidden print:block">{from?dateLabel(from):'The start'} to {to?dateLabel(to):'today'}</p>{/if}
 </div>

 <!-- The two parts, side by side from tablets up (and on paper). -->
 <div class="grid items-start gap-4 lg:grid-cols-2 print:grid-cols-2">
  {@render side('Added stock','in',added,showIn,()=>showIn+=step)}
  {@render side('Deducted stock','out',deducted,showOut,()=>showOut+=step)}
 </div>

 {#if checks.length}
  <section class="overflow-hidden rounded-xl border bg-white" aria-label="Stock checks">
   <header class="flex items-center justify-between gap-2 border-b bg-muted/60 px-4 py-2.5"><h3 class="flex items-center gap-2 font-semibold"><ClipboardCheck class="size-4"/>Stock checks</h3><span class="label">Weighed by hand; they move nothing</span></header>
   <div class="overflow-x-auto"><table class="data-table w-full"><thead><tr><th class="w-28">Date</th><th>Entry</th><th class="num">Physical</th><th class="num">Computer</th><th class="num">Difference</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
    {#each checks as r (r.id)}{@const diff=r.weightMg-r.bookMg}<tr data-menu={at.get(r.id)}>
     <td class="whitespace-nowrap">{dateLabel(dayOf(r))}</td>
     <td><a class="font-medium hover:underline" href={view(r)}>{r.name||r.code}</a><div class="label">{r.code}</div></td>
     <td class="num">{grams(r.weightMg)}</td><td class="num">{grams(r.bookMg)}</td>
     <td class={['num font-semibold',diff>0?'text-emerald-700':diff<0?'text-red-700':'']}>{signedGrams(diff)}</td>
     <td class="no-print">{@render actions(r)}</td>
    </tr>{/each}
   </tbody></table></div>
  </section>
 {/if}
</TableMenu>
