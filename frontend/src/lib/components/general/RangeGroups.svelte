<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { ChevronRight, ChevronsDownUp, ChevronsUpDown, FolderPlus, Pencil, Plus } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import PriorityBadge from './PriorityBadge.svelte';
 import RangeGroupForm from './RangeGroupForm.svelte';
 import TableMenu from './TableMenu.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { flatViews, grams, groupRangeLabel, isImitation, isShort, rangeTree, settingsOf, stockChip, type Company, type ERPRecord, type Metal, type RangeGroup, type RangeView } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 // Products → Range groups: the metal's groups as a tree (Chain, and inside it Rope 50–60), each with its products and the stock
 // lines it counts: its own touch range, else the one of the group it sits in, else every touch (a plain group such as Chain).
 // Stock bought or added at a touch shows at once in the groups of that product that count it.
 // query: the list's search; a group shows when its place matches (all its products) or some of its products do (those), with
 // the groups above it.
 let {store,company,records,metal,writable,query,menu}: {store:WorkspaceStore;company:Company;records:ERPRecord[];metal:Metal;writable:boolean;query:string;menu:(r:ERPRecord)=>MenuList}=$props();
 let tree=$derived(rangeTree(company,records,metal));
 let groups=$derived((company.rangeGroups??[]).filter(g=>g.metal===metal));
 let imitation=$derived(isImitation(settingsOf(company),metal));
 const has=(text:string)=>text.toLowerCase().includes(query.toLowerCase());
 // The tree a search leaves: matching groups whole, others with their matching products, and the groups holding either.
 const narrow=(list:RangeView[]):RangeView[]=> (list ?? []).flatMap(v=>{if(!v) return []; if(has(v.path ?? ''))return [v];const kids=narrow(v.kids ?? []);const members=(v.members ?? []).filter(m=>m?.product && has(`${m.product.name} ${m.product.code}`));return members.length||kids.length?[{...v,members,kids}]:[]});
 let views=$derived(!query?tree:narrow(tree));
 let flat=$derived(flatViews(views));
 // Right-click a product row for the list's menu: rows are every product shown, in order.
 let rows=$derived((flat ?? []).flatMap(v=>(v?.members??[]).map(m=>m.product).filter(Boolean)));
 let at=$derived(new Map(rows.map((x,i)=>[x.id,i])));
 // IDs of the collapsed groups.
 const memory=pageMemory<{shut:string[]}>('ranges');
 let shut=$state<string[]>(memory.was?.shut??[]);
 $effect(()=>memory.keep({shut:[...shut]}));
 const toggle=(id:string)=>shut=shut.includes(id)?shut.filter(x=>x!==id):[...shut,id];
 let formOpen=$state(false);let editing=$state<RangeGroup|null>(null);let parent=$state('');
 function openForm(g:RangeGroup|null,inside=''){editing=g;parent=inside;formOpen=true}
 let products=$derived(records.filter(r=>r.kind==='products'&&r.metal===metal));
</script>
{#snippet group(v:RangeView)}{const open=$derived(!!query||!shut.includes(v.group.id))}<section class={['min-w-0 overflow-hidden rounded-lg border',v.depth&&'border-l-4']}>
 <div class="flex flex-wrap items-center justify-between gap-2 bg-muted px-4 py-2.5">
  <h3 class="min-w-0"><button type="button" class="flex min-w-0 items-center gap-2 text-left" aria-expanded={open} disabled={!!query} onclick={()=>toggle(v.group.id)}><ChevronRight class={`no-print size-4 shrink-0 transition-transform${open?' rotate-90':''}`}/><span class="min-w-0"><span class="block font-semibold">{v.group.name}</span><span class="label block tabular-nums">{v.depth?`${v.path} · `:''}{imitation?'Whole stock':groupRangeLabel(groups,v.group)} · {v.members.length} product{v.members.length===1?'':'s'}{v.kids.length?` · ${v.kids.length} group${v.kids.length===1?'':'s'} inside`:''}</span></span></button></h3>
  <div class="flex flex-wrap items-center gap-2">
   {#if v.low.length}<span class="bg-destructive rounded-full px-2 py-0.5 text-xs font-semibold text-white tabular-nums">{v.low.length} low</span>{/if}
   {#if v.lowInside>v.low.length}<span class="rounded-full border border-destructive px-2 py-0.5 text-xs font-semibold text-destructive tabular-nums">{v.lowInside-v.low.length} low inside</span>{/if}
   {#if v.members.length}<span class="text-right tabular-nums"><span class="block font-semibold">{grams(v.held)}</span><span class="label block">{v.min?`Minimums ${grams(v.min)} together`:'No alert'}</span></span>{/if}
   <!-- The groups inside are part of it: products moved down into them still count here, through them. -->
   {#if v.kids.length&&v.heldAll!==v.held}<span class="text-right tabular-nums" title="Its own products and those of every group inside it"><span class="block font-semibold">{grams(v.heldAll)}</span><span class="label block">With groups inside</span></span>{/if}
   {#if writable}<Button class="no-print" variant="ghost" size="sm" title="Make a group inside this one" onclick={()=>openForm(null,v.group.id)}><FolderPlus data-icon="inline-start"/>Group inside</Button><Button class="no-print" variant="outline" size="sm" onclick={()=>openForm(v.group)}><Pencil data-icon="inline-start"/>Edit</Button>{/if}
  </div>
 </div>
 {#if open}
  {#if v.members.length}<div class="overflow-x-auto border-t px-2"><Table.Root class="data-table w-full"><thead><tr><th>Product</th><th>{imitation?'Stock':'Purities it counts'}</th><th class="num">In stock</th><th class="num">Minimum</th><th>Low stock</th></tr></thead><tbody>
   {#each v.members as m (m.product.id)}<tr data-menu={at.get(m.product.id)}><td><a class="font-medium hover:underline" href={`/products/${m.product.id}`}>{m.product.name}</a><div class="label">{m.product.code}</div></td>
    <td class="min-w-48">{#each m.stocks as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{stockChip(s)}</span>{:else}<span class="label">No stock it counts</span>{/each}</td><td class="num">{grams(m.held)}</td><td class="num">{m.min?grams(m.min):'No alert'}</td><td>{#if isShort(m)}<span class="flex flex-wrap items-center gap-1.5"><PriorityBadge held={m.held} min={m.min}/><span class="label tabular-nums">short {grams(m.min-m.held)}</span></span>{:else}<span class="label">{m.min?'In stock':'—'}</span>{/if}</td></tr>{/each}
  </tbody></Table.Root></div>
  {:else if !v.kids.length}<p class="label border-t px-4 py-3">{(v.group.productIds ?? []).length?'Its products were deleted. Edit the group to choose others.':'No products or groups in it yet. Edit it to tick products, or make a group inside it.'}</p>{/if}
  {#if v.kids.length}<div class="grid gap-3 border-t p-3 pl-5">{#each v.kids as k (k.group.id)}{@render group(k)}{/each}</div>{/if}
 {/if}
</section>{/snippet}
<TableMenu {rows} {menu} class="grid gap-4">
 <div class="no-print flex flex-wrap items-center justify-between gap-2">
  <p class="label max-w-2xl">A group holds the products you choose, such as Chain, and groups can sit inside groups. Give a group a purity range, such as Chain 50–60, and it counts only stock at those purities; without one it counts the range of the group it sits in, else every purity. Many groups can share a range under other names. Each product has a minimum in a group: its stock there, added together, at that or less is low stock, shown group by group under Low stock and by email.</p>
  <div class="flex gap-2">{#if tree.length}<Button variant="outline" size="sm" disabled={!!query} onclick={()=>shut=[]}><ChevronsUpDown data-icon="inline-start"/>Expand all</Button><Button variant="outline" size="sm" disabled={!!query} onclick={()=>shut=flatViews(tree).map(v=>v.group.id)}><ChevronsDownUp data-icon="inline-start"/>Collapse all</Button>{/if}
   {#if writable}<Button size="sm" onclick={()=>openForm(null)}><Plus data-icon="inline-start"/>New group</Button>{/if}</div>
 </div>
 {#each views as v (v.group.id)}{@render group(v)}{:else}<p class="rounded-lg border px-4 py-12 text-center font-medium">{query?'No matching groups':`No ${metal.toLowerCase()} groups yet`}</p>{/each}
</TableMenu>
{#if formOpen}<RangeGroupForm bind:open={formOpen} group={editing} {parent} {metal} {imitation} {groups} {products} {store}/>{/if}
