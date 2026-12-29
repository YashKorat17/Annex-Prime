<script lang="ts">
 import { fit } from '$lib/fit';
 import { pageMemory } from '$lib/router.svelte';
 import * as Table from '$lib/components/ui/table';
 import { ArrowDownToLine, ArrowUpFromLine, ChevronLeft, ChevronRight, ClipboardCheck, Eye, Pencil, Trash2, Printer, Plus, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import TableMenu from '../general/TableMenu.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import { Input } from '$lib/components/ui/input';
 import DatePresets from '../general/DatePresets.svelte';
 import { buildMetalStatement } from '$lib/statement';
 import { grams, signedGrams, dateLabel, today, metalStock, canEdit, canDelete, editLock, deleteLock, type Company, type ERPRecord, type Metal } from '$lib/types';
 // Metal stock (/metal-stock) as one canvas: what is in stock, then the entries day by day, newest first — each date a title with
 // that day's totals, stock added (green) on one side and stock deducted (red) on the other — a page of days at a time, and the
 // stock checks under them, which weigh and move nothing. Every entry is already in the browser, so turning a page asks nothing
 // of the server, and only one page of days is drawn. rows are the
 // entries the page's search leaves; From and To narrow both tables. Opening and closing count every entry, search or not.
 let {company, records, rows, metal, writable, remove, menu=()=>[]}:{company:Company;records:ERPRecord[];rows:ERPRecord[];metal:Metal;writable:boolean;remove:(r:ERPRecord)=>void;menu?:(r:ERPRecord)=>MenuList}=$props();
 // Right-click an entry (long-press on a phone) for its menu: each row is marked with its place in rows.
 let at=$derived(new Map(rows.map((x,i)=>[x.id,i])));
 // Come back to (Back), the book stands as it was left.
 const memory=pageMemory<{from:string;to:string;page:number}>('metal-stock'),was=memory.was;
 let from=$state(was?.from??'');let to=$state(was?.to??'');
 // Days a page.
 const perPage=10;let page=$state(was?.page??0);
 $effect(()=>memory.keep({from,to,page}));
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
 // The days in the dates chosen, newest first, each with its added and deducted entries and totals.
 type Day={date:string;added:ERPRecord[];deducted:ERPRecord[];inMg:number;outMg:number};
 let days=$derived.by(()=>{const by=new Map<string,Day>();for(const r of ranged){if(r.direction==='check')continue;let d=by.get(dayOf(r));if(!d)by.set(dayOf(r),d={date:dayOf(r),added:[],deducted:[],inMg:0,outMg:0});
  if(r.direction==='in'){d.added.push(r);d.inMg+=r.weightMg}else{d.deducted.push(r);d.outMg+=r.weightMg}}return [...by.values()]});
 let pages=$derived(Math.max(1,Math.ceil(days.length/perPage)));
 $effect(()=>{if(page>pages-1)page=pages-1});
 let shownDays=$derived(days.slice(page*perPage,page*perPage+perPage));
 function clearDates(){from='';to='';page=0}
</script>

{#snippet actions(r:ERPRecord)}
 <div class="flex justify-end gap-0.5">
  <Button variant="ghost" size="icon-sm" href={view(r)} aria-label={`View ${r.code}`} title="View"><Eye/></Button>
  {#if writable&&canEdit(r)}<Button variant="ghost" size="icon-sm" href={`${view(r)}/edit`} aria-label={`Edit ${r.code}`} title="Edit"><Pencil/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be edited`} title={writable?editLock(r):'Your role cannot edit'}><Pencil/></Button>{/if}
  {#if writable&&canDelete(r)}<Button variant="ghost" size="icon-sm" aria-label={`Delete ${r.code}`} title="Delete" onclick={()=>remove(r)}><Trash2/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be deleted`} title={writable?deleteLock(r):'Your role cannot delete'}><Trash2/></Button>{/if}
  <Button variant="ghost" size="icon-sm" href={`${view(r)}?print=1`} aria-label={`Print ${r.code}`} title="Print"><Printer/></Button>
 </div>
{/snippet}

<!-- One side of a day: green for stock added, red for stock deducted. -->
{#snippet side(tone:'in'|'out',list:ERPRecord[],sum:number)}
 {const green=$derived(tone==='in')}
 <div class="min-w-0">
  <div class={['flex items-center justify-between gap-2 px-3 py-1.5 text-sm font-semibold',green?'bg-emerald-50 text-emerald-800':'bg-red-50 text-red-800']}><span class="flex items-center gap-1.5">{#if green}<ArrowDownToLine class="size-4"/>Added{:else}<ArrowUpFromLine class="size-4"/>Deducted{/if}</span><span class="tabular-nums">{list.length?`${green?'+':'−'}${grams(sum)}`:'—'}</span></div>
  {#if list.length}<Table.Root class="data-table w-full"><tbody>
   {#each list as r (r.id)}<tr data-menu={at.get(r.id)}>
    <td class="min-w-36"><a class="font-medium hover:underline" href={view(r)}>{r.name||r.code}</a><div class="label">{r.code}{r.purity?` · ${r.purity}`:''} · {source(r)}</div></td>
    <td class={['num font-semibold whitespace-nowrap',green?'text-emerald-700':'text-red-700']}>{green?'+':'−'}{grams(r.weightMg)}</td>
    <td class="no-print w-px">{@render actions(r)}</td>
   </tr>{/each}
  </tbody></Table.Root>{:else}<p class="label px-3 py-3">{green?'Nothing added this day.':'Nothing deducted this day.'}</p>{/if}
 </div>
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
     <div class="rounded-2xl border border-emerald-200 bg-emerald-50 p-3"><div class="text-xs font-medium text-emerald-800">Added</div><div {@attach fit} class="text-lg font-semibold text-emerald-700 tabular-nums">+{grams(inMg)}</div><div class="label">{added.length} entr{added.length===1?'y':'ies'}</div></div>
     <div class="rounded-2xl border border-red-200 bg-red-50 p-3"><div class="text-xs font-medium text-red-800">Deducted</div><div {@attach fit} class="text-lg font-semibold text-red-700 tabular-nums">−{grams(outMg)}</div><div class="label">{deducted.length} entr{deducted.length===1?'y':'ies'}</div></div>
     <div class="col-span-2 rounded-2xl border p-3 sm:col-span-1"><div class="text-xs font-medium">Net {from||to?'in these dates':'of all entries'}</div><div {@attach fit} class={['text-lg font-semibold tabular-nums',inMg-outMg>0?'text-emerald-700':inMg-outMg<0?'text-red-700':'']}>{signedGrams(inMg-outMg)}</div><div class="label">{book?`Opening ${grams(book.openingMg)} → closing ${grams(book.closingMg)}`:'Added − deducted'}</div></div>
    </div>
    <!-- Added against deducted, as one bar. -->
    <div class="flex h-2.5 overflow-hidden rounded-full bg-muted" role="img" aria-label={`Added ${grams(inMg)}, deducted ${grams(outMg)}`}>{#if inMg+outMg}<div class="h-full bg-emerald-500" style:width={`${inShare}%`}></div><div class="h-full bg-red-500" style:width={`${100-inShare}%`}></div>{/if}</div>
   </div>
  </div>
  <div class="no-print mt-4 flex flex-wrap items-end gap-3 border-t pt-4">
   <label class="grid gap-1.5"><span class="label">From</span><Input type="date" bind:value={from} max={to||today()} oninput={()=>page=0}/></label>
   <label class="grid gap-1.5"><span class="label">To</span><Input type="date" bind:value={to} min={from||undefined} oninput={()=>page=0}/></label>
   {#if from||to}<Button variant="ghost" onclick={clearDates}><X data-icon="inline-start"/>All dates</Button>{/if}
   {#if writable}<span class="ml-auto flex flex-wrap gap-2"><Button variant="outline" class="border-emerald-300 text-emerald-700 hover:bg-emerald-50" href="/metal-stock/new"><ArrowDownToLine data-icon="inline-start"/>Add stock</Button><Button variant="outline" class="border-red-300 text-red-700 hover:bg-red-50" href="/metal-stock/new?out"><ArrowUpFromLine data-icon="inline-start"/>Deduct stock</Button></span>{/if}
  </div>
  <div class="no-print mt-3"><DatePresets bind:from bind:to allTo="" onpick={()=>page=0}/></div>
  {#if from||to}<p class="label mt-2 hidden print:block">{from?dateLabel(from):'The start'} to {to?dateLabel(to):'today'}</p>{/if}
 </div>

 <!-- Day by day, newest first: each date with its totals, stock added on the left and deducted on the right (side by side from
      tablets up, and on paper), a page of days at a time. -->
 {#each shownDays as d (d.date)}
  <section class="overflow-hidden rounded-xl border bg-white print:break-inside-avoid" aria-label={dateLabel(d.date)}>
   <header class="flex flex-wrap items-center justify-between gap-2 border-b bg-muted/60 px-4 py-2.5">
    <h3 class="font-semibold">{dateLabel(d.date)}</h3>
    <div class="flex flex-wrap gap-x-4 text-sm tabular-nums"><span class="text-emerald-700">+{grams(d.inMg)}</span><span class="text-red-700">−{grams(d.outMg)}</span><span class={['font-semibold',d.inMg-d.outMg>0?'text-emerald-700':d.inMg-d.outMg<0?'text-red-700':'']}>Net {signedGrams(d.inMg-d.outMg)}</span></div>
   </header>
   <div class="grid divide-y lg:grid-cols-2 lg:divide-x lg:divide-y-0 print:grid-cols-2 print:divide-x print:divide-y-0">{@render side('in',d.added,d.inMg)}{@render side('out',d.deducted,d.outMg)}</div>
  </section>
 {:else}
  <div class="grid place-items-center gap-2 rounded-xl border bg-white px-4 py-10 text-center">
   <p class="label">{from||to?'Nothing added or deducted in these dates.':'No stock added or deducted yet.'}</p>
   {#if writable&&!from&&!to}<div class="flex flex-wrap justify-center gap-2"><Button size="sm" variant="outline" href="/metal-stock/new"><Plus data-icon="inline-start"/>Add stock</Button><Button size="sm" variant="outline" href="/metal-stock/new?out"><Plus data-icon="inline-start"/>Deduct stock</Button></div>{/if}
  </div>
 {/each}
 {#if pages>1}<nav class="no-print flex flex-wrap items-center justify-center gap-2" aria-label="Pages of days">
  <Button variant="outline" size="sm" disabled={page===0} onclick={()=>{page--;scrollTo({top:0})}}><ChevronLeft data-icon="inline-start"/>Newer</Button>
  <span class="label tabular-nums">Days {page*perPage+1}–{Math.min(days.length,(page+1)*perPage)} of {days.length} · page {page+1} of {pages}</span>
  <Button variant="outline" size="sm" disabled={page>=pages-1} onclick={()=>{page++;scrollTo({top:0})}}>Older<ChevronRight data-icon="inline-end"/></Button>
 </nav>{/if}

 {#if checks.length}
  <section class="overflow-hidden rounded-xl border bg-white" aria-label="Stock checks">
   <header class="flex items-center justify-between gap-2 border-b bg-muted/60 px-4 py-2.5"><h3 class="flex items-center gap-2 font-semibold"><ClipboardCheck class="size-4"/>Stock checks</h3><span class="label">Weighed by hand; they move nothing</span></header>
   <div class="overflow-x-auto"><Table.Root class="data-table w-full"><thead><tr><th class="w-28">Date</th><th>Entry</th><th class="num">Physical</th><th class="num">Computer</th><th class="num">Difference</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
    {#each checks as r (r.id)}{const diff=$derived(r.weightMg-r.bookMg)}<tr data-menu={at.get(r.id)}>
     <td class="whitespace-nowrap">{dateLabel(dayOf(r))}</td>
     <td><a class="font-medium hover:underline" href={view(r)}>{r.name||r.code}</a><div class="label">{r.code}</div></td>
     <td class="num">{grams(r.weightMg)}</td><td class="num">{grams(r.bookMg)}</td>
     <td class={['num font-semibold',diff>0?'text-emerald-700':diff<0?'text-red-700':'']}>{signedGrams(diff)}</td>
     <td class="no-print">{@render actions(r)}</td>
    </tr>{/each}
   </tbody></Table.Root></div>
  </section>
 {/if}
</TableMenu>
