<script lang="ts">
 import { ChevronRight, ChevronsDownUp, ChevronsUpDown, Pencil, Plus } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import PriorityBadge from './PriorityBadge.svelte';
 import RangeGroupForm from './RangeGroupForm.svelte';
 import TableMenu from './TableMenu.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { grams, isShort, rangeLabel, rangeViews, stockChip, type Company, type ERPRecord, type Metal, type RangeGroup, type RangeView } from '$lib/types';
 // Products → Range groups: each named touch range of the metal (lowest range first) with its products and their touches
 // in the range. Stock bought or added at a touch shows at once in the groups of that product whose range holds it.
 // query: the list's search; a group shows when its name matches (all its products) or some of its products do (those).
 let {store,company,records,metal,writable,query,menu}: {store:WorkspaceStore;company:Company;records:ERPRecord[];metal:Metal;writable:boolean;query:string;menu:(r:ERPRecord)=>MenuList}=$props();
 let all=$derived(rangeViews(company,records,metal));
 const has=(text:string)=>text.toLowerCase().includes(query.toLowerCase());
 let views=$derived(!query?all:all.flatMap(v=>has(v.group.name)?[v]:(()=>{const members=v.members.filter(m=>has(`${m.product.name} ${m.product.code}`));return members.length?[{...v,members}]:[]})()));
 // Right-click a product row for the list's menu: rows are every product shown, in order.
 let rows=$derived(views.flatMap(v=>v.members.map(m=>m.product)));
 let at=$derived(new Map(rows.map((x,i)=>[x.id,i])));
 // IDs of the collapsed groups.
 let shut=$state<string[]>([]);
 const toggle=(id:string)=>shut=shut.includes(id)?shut.filter(x=>x!==id):[...shut,id];
 let formOpen=$state(false);let editing=$state<RangeGroup|null>(null);
 function openForm(g:RangeGroup|null){editing=g;formOpen=true}
 let products=$derived(records.filter(r=>r.kind==='products'&&r.metal===metal));
</script>
{#snippet group(v:RangeView)}{@const open=!!query||!shut.includes(v.group.id)}<section class="min-w-0 rounded-lg border">
 <div class="flex flex-wrap items-center justify-between gap-2 bg-muted px-4 py-2.5">
  <h3 class="min-w-0"><button type="button" class="flex min-w-0 items-center gap-2 text-left" aria-expanded={open} disabled={!!query} onclick={()=>toggle(v.group.id)}><ChevronRight class={`no-print size-4 shrink-0 transition-transform${open?' rotate-90':''}`}/><span class="min-w-0"><span class="block font-semibold">{v.group.name}</span><span class="label block tabular-nums">Touch {rangeLabel(v.group)} · {v.members.length} product{v.members.length===1?'':'s'}</span></span></button></h3>
  <div class="flex flex-wrap items-center gap-2">
   {#if v.low.length}<span class="bg-destructive rounded-full px-2 py-0.5 text-xs font-semibold text-white tabular-nums">{v.low.length} low</span>{/if}
   <span class="text-right tabular-nums"><span class="block font-semibold">{grams(v.held)}</span><span class="label block">{v.min?`Minimums ${grams(v.min)} together`:'No alert'}</span></span>
   {#if writable}<Button class="no-print" variant="outline" size="sm" onclick={()=>openForm(v.group)}><Pencil data-icon="inline-start"/>Edit</Button>{/if}
  </div>
 </div>
 {#if open}<div class="overflow-x-auto border-t px-2"><table class="data-table w-full"><thead><tr><th>Product</th><th>Touches in range</th><th class="num">In stock</th><th class="num">Minimum</th><th>Low stock</th></tr></thead><tbody>
  {#each v.members as m (m.product.id)}<tr data-menu={at.get(m.product.id)}><td><a class="font-medium hover:underline" href={`/products/${m.product.id}`}>{m.product.name}</a><div class="label">{[m.product.code,m.product.group].filter(Boolean).join(' · ')}</div></td>
   <td class="min-w-48">{#each m.stocks as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{stockChip(s)}</span>{:else}<span class="label">No stock in this range</span>{/each}</td><td class="num">{grams(m.held)}</td><td class="num">{m.min?grams(m.min):'No alert'}</td><td>{#if isShort(m)}<span class="flex flex-wrap items-center gap-1.5"><PriorityBadge held={m.held} min={m.min}/><span class="label tabular-nums">short {grams(m.min-m.held)}</span></span>{:else}<span class="label">{m.min?'In stock':'—'}</span>{/if}</td></tr>
  {:else}<tr><td colspan="5" class="label">Its products were deleted. Edit the group to choose others.</td></tr>{/each}
 </tbody></table></div>{/if}
</section>{/snippet}
<TableMenu {rows} {menu} class="grid gap-4">
 <div class="no-print flex flex-wrap items-center justify-between gap-2">
  <p class="label max-w-2xl">A range group is a name and a touch range, such as Chain 50–60, with the products you choose, each with a minimum. Many groups can share a range under other names. Stock bought or added at a touch counts in the groups of that product whose range holds it. Low stock is product by product: a product's touches in the range, added together, against its minimum; at the minimum or less you are told, here, at the top of the app and by email.</p>
  <div class="flex gap-2">{#if all.length}<Button variant="outline" size="sm" disabled={!!query} onclick={()=>shut=[]}><ChevronsUpDown data-icon="inline-start"/>Expand all</Button><Button variant="outline" size="sm" disabled={!!query} onclick={()=>shut=all.map(v=>v.group.id)}><ChevronsDownUp data-icon="inline-start"/>Collapse all</Button>{/if}
   {#if writable}<Button size="sm" onclick={()=>openForm(null)}><Plus data-icon="inline-start"/>New range group</Button>{/if}</div>
 </div>
 {#each views as v (v.group.id)}{@render group(v)}{:else}<p class="rounded-lg border px-4 py-12 text-center font-medium">{query?'No matching range groups':`No ${metal.toLowerCase()} range groups yet`}</p>{/each}
</TableMenu>
{#if formOpen}<RangeGroupForm bind:open={formOpen} group={editing} {metal} {products} {store}/>{/if}
