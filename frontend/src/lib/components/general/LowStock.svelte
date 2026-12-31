<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { BrainCircuit, ChevronRight, ChevronsDownUp, ChevronsUpDown, ExternalLink, FileDown, Network, Printer, RefreshCw, ShoppingCart, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import PriorityBadge from './PriorityBadge.svelte';
 import TableMenu from './TableMenu.svelte';
 import LowOrderDialog from './LowOrderDialog.svelte';
 import { byNeed, lowNeed, lowTree, needWords, type LowGroup, type LowRow } from '$lib/lowstock';
 import { loadReorder, type ReorderItem, type ReorderPlan, type ReorderSent } from '$lib/ai';
 import type { MenuList } from '$lib/rowmenu';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { canRead, hasFeature, dateLabel, grams, isImitation, settingsOf, stockChip, touchAsked, viewRange, type Company, type ERPRecord, type Metal, type Priority } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 import { withPDF } from '$lib/waiting.svelte';
 // Products → Low stock: every product at its minimum or less, group by group as the range groups nest, then those under their own
 // minimum. Each row's priority comes from AnnexOne AI's demand forecast (what it sells a day at the touches the row counts, against
 // the time an order takes); a product never sold goes by how much of its minimum is missing. A row on an open purchase order is
 // tagged Ordered until the order is filled (made into a purchase invoice or completed) or cancelled: an order made here only in the
 // group it was ordered from, so a product low in two groups and ordered for one stays Not ordered in the other. Tick rows to order them from a
 // vendor or customer in one purchase order, then print its order slip. query: the list's search.
 let {store,company,records,metal,writable,query,menu}: {store:WorkspaceStore;company:Company;records:ERPRecord[];metal:Metal;writable:boolean;query:string;menu:(r:ERPRecord)=>MenuList}=$props();
 let imitation=$derived(isImitation(settingsOf(company),metal));
 // The reorder plan of every product of the metal: loaded when the tab opens, again when the metal changes or Refresh is pressed.
 let plan=$state<ReorderPlan|null>(null);let planning=$state(false);let planError=$state('');
 // AI priority also needs Statistics in the account's plan (root console → Plans).
 // The plan is worked out of these, so it is for roles that read them all.
 let aiAllowed=$derived(['invoices','orders','customers','retail'].every(k=>canRead(store.user?.role??'',k))&&hasFeature('ai'));
 async function loadPlan(){if(!aiAllowed)return;const m=metal;planning=true;planError='';try{const p=await loadReorder(m,{lead:7,cover:30,service:95},true);if(m===metal)plan=p}catch(e){if(m===metal){plan=null;planError=(e as Error).message}}finally{planning=false}}
 let planFor='';
 $effect(()=>{if(metal!==planFor){planFor=metal;plan=null;void loadPlan()}});
 let items=$derived(new Map<string,ReorderItem>((plan?.items??[]).map(i=>[i.id,i])));
 let tree=$derived(lowTree(company,records,metal));
 const need=(r:LowRow)=>lowNeed(r,plan,items);
 // All, those not on an order yet, or those already ordered; and a priority.
 const memory=pageMemory<{show:'all'|'todo'|'ordered';level:''|Priority;shut:string[]}>('low'),was=memory.was;
 let show=$state<'all'|'todo'|'ordered'>(was?.show??'all');let level=$state<''|Priority>(was?.level??'');
 const keep=(r:LowRow)=>(show==='all'||(show==='ordered')===(r.ordered.length>0))&&(!level||need(r).priority===level)&&(!query||`${r.product.name} ${r.product.code} ${r.view?.path??''}`.toLowerCase().includes(query.toLowerCase()));
 type Shown={g:LowGroup;rows:LowRow[];kids:Shown[];count:number};
 const narrow=(g:LowGroup):Shown|null=>{const kids=(g?.kids??[]).map(narrow).filter((x):x is Shown=>!!x);const rows=byNeed((g?.rows??[]).filter(keep),need);const count=rows.length+kids.reduce((s,k)=>s+k.count,0);return count?{g,rows,kids,count}:null};
 let groups=$derived((tree?.groups ?? []).map(narrow).filter((x):x is Shown=>!!x));
 let own=$derived(byNeed((tree?.own ?? []).filter(keep),need));
 const flat=(list:Shown[]):LowRow[]=> (list ?? []).flatMap(s=>[...(s?.rows ?? []),...flat(s?.kids ?? [])]);
 // Every row on screen, in order: right-click one for the product's menu.
 let shown=$derived([...flat(groups),...own]);
 let at=$derived(new Map(shown.map((r,i)=>[r.key,i])));
 let counts=$derived(Object.fromEntries((['high','medium','low'] as Priority[]).map(p=>[p,tree.all.filter(r=>need(r).priority===p).length])) as Record<Priority,number>);
 // Ticked rows by key; one gone (stock came in) drops out.
 let chosen=$state<string[]>([]);
 let picked=$derived(tree.all.filter(r=>chosen.includes(r.key)));
 const tick=(keys:string[],on:boolean)=>chosen=on?[...new Set([...chosen,...keys])]:chosen.filter(k=>!keys.includes(k));
 let shut=$state<string[]>(was?.shut??[]);
 $effect(()=>memory.keep({show,level,shut:[...shut]}));
 const toggle=(id:string)=>shut=shut.includes(id)?shut.filter(x=>x!==id):[...shut,id];
 let ordering=$state(false);
 // The orders just made here, each with its slip.
 let made=$state<ReorderSent[]>([]);
 function done(sent:ReorderSent[]){made=[...sent,...made];chosen=[];void store.refresh().then(loadPlan).catch(()=>{})}
 async function slip(id:string,pdf:boolean){try{await withPDF(`slip:${id}:${pdf}`,async m=>{const {record,records}=await store.papers({kind:'orders',id});return (pdf?m.exportOrderSlipPDF:m.printOrderSlip)(record,company,records)})}catch(e){toast.error((e as Error).message)}}
 async function lowPDF(){try{await withPDF('low-stock',pdf=>pdf.exportLowStockPDF(company,records,metal,planning?undefined:plan))}catch(e){toast.error((e as Error).message)}}
 const filters:[typeof show,string][]=[['all','All'],['todo','Not ordered'],['ordered','Ordered']];
</script>
{#snippet row(r:LowRow)}{const n=$derived(need(r))}<tr data-menu={at.get(r.key)}>
 {#if writable}<td class="no-print"><Checkbox aria-label={`Order ${r.product.name}`} checked={chosen.includes(r.key)} onCheckedChange={v=>tick([r.key],v)}/></td>{/if}
 <td><a class="font-medium hover:underline" href={`/products/${r.product.id}`}>{r.product.name}</a><div class="label">{r.product.code}</div></td>
 <td class="min-w-40">{#each r.stocks as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{stockChip(s)}</span>{:else}<span class="label">{r.view?'No stock it counts':'No stock'}</span>{/each}</td>
 <td class="num">{grams(r.held)}</td><td class="num">{grams(r.min)}</td><td class="num">{grams(r.min-r.held)}</td>
 <td class="min-w-44"><PriorityBadge held={r.held} min={r.min} priority={n.priority} note={needWords(n,grams)}/><div class="label mt-1">{needWords(n,grams)}</div></td>
 <td class="min-w-40">{#if r.ordered.length}<span class="inline-flex items-center rounded-full bg-blue-700 px-2 py-0.5 text-xs font-semibold text-white">Ordered</span>
  {#each r.ordered as o,i (o.orderId+i)}<div class="label mt-1"><a class="underline hover:text-black" href={`/orders/${o.orderId}`}>{o.code}</a> · {grams(o.weightMg)}{o.touchBps&&!imitation?` at ${touchAsked(o)}`:''} · {o.party}{o.dueDate?` · due ${dateLabel(o.dueDate)}`:''}</div>{/each}
  {:else}<span class="label">Not ordered</span>{/if}</td>
</tr>{/snippet}
{#snippet table(list:LowRow[])}<div class="overflow-x-auto border-t px-2"><Table.Root class="data-table w-full"><thead><tr>{#if writable}<th class="no-print"><Checkbox aria-label="Tick all these" checked={list.length>0&&list.every(r=>chosen.includes(r.key))} onCheckedChange={v=>tick(list.map(r=>r.key),v)}/></th>{/if}<th>Product</th><th>{imitation?'Stock':'Purities it counts'}</th><th class="num">In stock</th><th class="num">Minimum</th><th class="num">Short</th><th>Priority</th><th>Ordered</th></tr></thead>
 <tbody>{#each list as r (r.key)}{@render row(r)}{/each}</tbody></Table.Root></div>{/snippet}
{#snippet group(s:Shown)}{const open=$derived(!shut.includes(s.g.view.group.id))}{const every=$derived([...s.rows,...flat(s.kids)])}<section class={['min-w-0 overflow-hidden rounded-lg border',s.g.view.depth&&'border-l-4']}>
 <div class="flex flex-wrap items-center justify-between gap-2 bg-muted px-4 py-2.5">
  <h3 class="min-w-0"><button type="button" class="flex min-w-0 items-center gap-2 text-left" aria-expanded={open} onclick={()=>toggle(s.g.view.group.id)}><ChevronRight class={`no-print size-4 shrink-0 transition-transform${open?' rotate-90':''}`}/><span class="min-w-0"><span class="block font-semibold">{s.g.view.group.name}</span><span class="label block tabular-nums">{s.g.view.depth?`${s.g.view.path} · `:''}{imitation?'whole stock':viewRange(s.g.view)} · {s.count} low{s.rows.length&&s.kids.length?` (${s.rows.length} here)`:''}</span></span></button></h3>
  {#if writable}<label class="no-print flex items-center gap-2 text-sm"><Checkbox checked={every.every(r=>chosen.includes(r.key))} onCheckedChange={v=>tick(every.map(r=>r.key),v)}/>Tick all {every.length}</label>{/if}
 </div>
 {#if open}{#if s.rows.length}{@render table(s.rows)}{/if}{#if s.kids.length}<div class="grid gap-3 border-t p-3 pl-5">{#each s.kids as k (k.g.view.group.id)}{@render group(k)}{/each}</div>{/if}{/if}
</section>{/snippet}
<TableMenu rows={shown.map(r=>r.product)} {menu} class="grid gap-4">
 <div class="no-print grid gap-3">
  <div class="flex flex-wrap items-center justify-between gap-2">
   <p class="label flex max-w-3xl items-start gap-2"><BrainCircuit class="mt-0.5 size-4 shrink-0"/>{#if !aiAllowed}Priority is how much of each minimum is missing.{:else if planning}Working out priorities from AnnexOne AI's demand forecast…{:else if plan}Priority from AnnexOne AI's demand forecast: High runs out before an order would arrive, Medium within that and {plan.cover} days more, Low later or not selling. Never sold: by how much is missing.{:else}AnnexOne AI could not be reached ({planError}), so priority is how much of each minimum is missing.{/if}</p>
   <div class="flex flex-wrap gap-2">
    {#if aiAllowed}<Button variant="ghost" size="sm" disabled={planning} onclick={loadPlan}><RefreshCw data-icon="inline-start" class={planning?'animate-spin':''}/>Refresh AI</Button>{/if}
    <Button variant="outline" size="sm" disabled={!tree.all.length} onclick={lowPDF}><FileDown data-icon="inline-start"/>Low stock PDF</Button>
    {#if writable}<Button size="sm" disabled={!picked.length} onclick={()=>ordering=true}><ShoppingCart data-icon="inline-start"/>Create order{picked.length?` (${picked.length})`:''}</Button>{/if}
   </div>
  </div>
  <div class="flex flex-wrap items-center gap-2">
   <ToggleGroup.Root type="single" variant="outline" size="sm" value={show} onValueChange={v=>{if(v)show=v as typeof show}} aria-label="Show">{#each filters as [v,label] (v)}<ToggleGroup.Item value={v}>{label} {v==='all'?tree.all.length:tree.all.filter(r=>(v==='ordered')===(r.ordered.length>0)).length}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
   {#each (['high','medium','low'] as Priority[]) as p (p)}<Button size="sm" variant={level===p?'default':'outline'} class="rounded-full" aria-pressed={level===p} onclick={()=>level=level===p?'':p}>{({high:'High',medium:'Medium',low:'Low'})[p]} {counts[p]}</Button>{/each}
   {#if groups.length}<span class="ml-auto flex gap-2"><Button variant="outline" size="sm" onclick={()=>shut=[]}><ChevronsUpDown data-icon="inline-start"/>Expand all</Button><Button variant="outline" size="sm" onclick={()=>shut=(tree?.groups ?? []).flatMap(function ids(g:LowGroup):string[]{return [g?.view?.group?.id ?? '',...(g?.kids ?? []).flatMap(ids)]})}><ChevronsDownUp data-icon="inline-start"/>Collapse all</Button></span>{/if}
  </div>
  {#if made.length}<section class="rounded-lg border px-4 py-3"><div class="flex items-center justify-between gap-2"><p class="font-medium">Orders made</p><Button variant="ghost" size="icon-sm" aria-label="Hide" onclick={()=>made=[]}><X/></Button></div>
   <ul class="mt-1 grid gap-2">{#each made as s (s.id)}<li class="flex flex-wrap items-center gap-2 text-sm"><a href={`/orders/${s.id}`} class="font-medium hover:underline">{s.code}</a><span class="label">{s.vendor} · {s.lines} line{s.lines===1?'':'s'}</span>{#if s.onAes}<span class="inline-flex items-center gap-1 rounded bg-muted px-1.5 py-0.5 text-xs font-medium"><Network class="size-3"/>Sent on AES to {s.aesName}</span>{/if}
    <span class="ml-auto flex gap-1"><Button variant="outline" size="sm" onclick={()=>slip(s.id,false)}><Printer data-icon="inline-start"/>Order slip</Button><Button variant="ghost" size="sm" onclick={()=>slip(s.id,true)}><FileDown data-icon="inline-start"/>Slip PDF</Button><Button variant="ghost" size="sm" href={`/orders/${s.id}`}><ExternalLink data-icon="inline-start"/>Open</Button></span></li>{/each}</ul></section>{/if}
 </div>
 {#each groups as s (s.g.view.group.id)}{@render group(s)}{/each}
 {#if own.length}<section class="min-w-0 overflow-hidden rounded-lg border"><div class="bg-muted px-4 py-2.5"><h3 class="font-semibold">Under their own minimum</h3><p class="label">Products at their own minimum stock or less, every purity together.</p></div>{@render table(own)}</section>{/if}
 {#if !groups.length&&!own.length}<p class="rounded-lg border px-4 py-12 text-center font-medium">{tree.all.length?'No low stock matches':'Nothing is at or under its minimum stock'}</p>{/if}
</TableMenu>
{#if ordering}<LowOrderDialog bind:open={ordering} rows={picked} {items} {records} {metal} {imitation} {done}/>{/if}
