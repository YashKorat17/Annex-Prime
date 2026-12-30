<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { ChevronRight, ChevronsDownUp, ChevronsUpDown, FolderPlus, Pencil } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import Status from './Status.svelte';
 import TableMenu from './TableMenu.svelte';
 import OnHold from './OnHold.svelte';
 import type { Hold } from '$lib/onhold';
 import type { MenuList } from '$lib/rowmenu';
 import { groupPaths, groupTree, grams, isLow, piecesOf, qtyLabel, stockChip, stockTotal, type ERPRecord, type GroupNode, type Kind } from '$lib/types';
 // The Group wise list: the listed products or racks under their groups, a group inside a group nested under it.
 // chosen and tick: the same ticks as the Single list. searching: every group stays open, so matches show.
 let {kind,rows,writable,ticks,chosen,tick,searching,racksOf,lowRack,edit,addInside,menu,hold}: {kind:Kind;rows:ERPRecord[];writable:boolean;ticks:boolean;chosen:string[];tick:(ids:string[],on:boolean)=>void;searching:boolean;racksOf:(p:ERPRecord)=>{rack:ERPRecord;weightMg:number;pieces:number}[];lowRack:(r:ERPRecord)=>boolean;edit:(group:string)=>void;addInside:(group:string)=>void;menu:(r:ERPRecord)=>MenuList;hold:(p:ERPRecord)=>Hold|undefined}=$props();
 // Right-click a row for the list's menu: each row is marked with its place in rows.
 let at=$derived(new Map(rows.map((x,i)=>[x.id,i])));
 let isRack=$derived(kind==='racks');let word=$derived(isRack?'rack':'product');
 let groups=$derived(groupTree(rows,x=>x.group));
 // Paths of the collapsed groups; those with no group are path ''.
 let shut=$state<string[]>([]);
 const toggle=(path:string)=>shut=shut.includes(path)?shut.filter(x=>x!==path):[...shut,path];
 const weightOf=(x:ERPRecord)=>isRack?x.weightMg:stockTotal(x);
</script>
{#snippet tickCell(x:ERPRecord)}{#if ticks}<td class="no-print"><Checkbox aria-label={`Select ${x.name}`} checked={chosen.includes(x.id)} onCheckedChange={v=>tick([x.id],v)}/></td>{/if}{/snippet}
{#snippet group(g:GroupNode<ERPRecord>)}{const low=$derived(g.all.filter(x=>isRack?lowRack(x):isLow(x)).length)}{const open=$derived(searching||!shut.includes(g.path))}{const ids=$derived(g.all.map(x=>x.id))}{const ticked=$derived(ids.filter(id=>chosen.includes(id)).length)}<section class="min-w-0 overflow-hidden rounded-lg border">
 <div class="flex flex-wrap items-center justify-between gap-2 bg-muted px-4 py-2.5"><div class="flex min-w-0 items-center gap-2.5">{#if ticks}<Checkbox class="no-print" aria-label={`Select all in ${g.name||'No group'}`} checked={ticked===ids.length} indeterminate={ticked>0&&ticked<ids.length} onCheckedChange={v=>tick(ids,v)}/>{/if}<h3 class="min-w-0"><button type="button" class="flex min-w-0 items-center gap-2 text-left" aria-expanded={open} disabled={searching} onclick={()=>toggle(g.path)}><ChevronRight class={`no-print size-4 shrink-0 transition-transform${open?' rotate-90':''}`}/><span class="min-w-0"><span class="block font-semibold">{g.name||'No group'}</span><span class="label block">{g.all.length} {word}{g.all.length===1?'':'s'}{g.kids.length?` in ${g.kids.length+(g.rows.length?1:0)} part${g.kids.length+(g.rows.length?1:0)===1?'':'s'}`:''}{low?` · ${low} low`:''}</span></span></button></h3></div><div class="flex items-center gap-2"><span class="mr-1 font-semibold tabular-nums">{grams(g.all.reduce((s,x)=>s+weightOf(x),0))}</span>{#if writable&&g.name}{#if isRack}<Button class="no-print" variant="outline" size="sm" onclick={()=>addInside(g.path)}><FolderPlus data-icon="inline-start"/>Group inside</Button>{/if}<Button class="no-print" variant="outline" size="sm" onclick={()=>edit(g.path)}><Pencil data-icon="inline-start"/>Edit</Button>{/if}</div></div>
 {#if open}{#if g.rows.length}<div class="overflow-x-auto border-t px-2"><Table.Root class="data-table w-full">
  {#if isRack}<thead><tr>{#if ticks}<th class="no-print"><span class="sr-only">Select</span></th>{/if}<th>Rack</th><th>Products</th><th class="num">Weight</th><th>Status</th></tr></thead><tbody>
   {#each g.rows as r (r.id)}<tr data-menu={at.get(r.id)}>{@render tickCell(r)}<td><a class="font-medium hover:underline" href={`/racks/${r.id}`}>{r.name}</a><div class="label">{r.code}</div></td><td class="min-w-48">{#each r.rackItems as i}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{i.productName} · {stockChip(i)}</span>{:else}<span class="label">Empty</span>{/each}</td><td class="num">{qtyLabel(r.weightMg,piecesOf(r.rackItems))}</td><td>{#if lowRack(r)}<Status value="low"/>{/if}</td></tr>{/each}
  </tbody>{:else}<thead><tr>{#if ticks}<th class="no-print"><span class="sr-only">Select</span></th>{/if}<th>Product</th><th>Stock</th><th>Racks</th><th class="num">Total</th><th>Status</th></tr></thead><tbody>
   {#each g.rows as p (p.id)}<tr data-menu={at.get(p.id)}>{@render tickCell(p)}<td><a class="font-medium hover:underline" href={`/products/${p.id}`}>{p.name}</a><div class="label">{p.code}</div></td><td class="min-w-48">{#each p.stocks as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{stockChip(s)}</span>{:else}<span class="label">No stock</span>{/each}</td><td class="min-w-32">{#each racksOf(p) as x (x.rack.id)}<a class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums hover:underline" href={`/racks/${x.rack.id}`}>{x.rack.name} · {qtyLabel(x.weightMg,x.pieces)}</a>{:else}<span class="label">None</span>{/each}</td><td class="num">{qtyLabel(stockTotal(p),piecesOf(p.stocks))}</td><td>{#if isLow(p)}<Status value="low"/>{:else}<span class="label">In stock</span>{/if}{#if hold(p)}<div class="mt-1"><OnHold hold={hold(p)} stock={{mg:stockTotal(p),pcs:piecesOf(p.stocks)}}/></div>{/if}</td></tr>{/each}
  </tbody>{/if}
 </Table.Root></div>{/if}
 {#if g.kids.length}<div class="grid gap-3 border-t p-3">{#each g.kids as kid (kid.path)}{@render group(kid)}{/each}</div>{/if}{/if}
</section>{/snippet}
<TableMenu {rows} {menu} class="grid gap-4">
 {#if groups.some(g=>g.name)}<div class="no-print flex justify-end gap-2"><Button variant="outline" size="sm" disabled={searching} onclick={()=>shut=[]}><ChevronsUpDown data-icon="inline-start"/>Expand all</Button><Button variant="outline" size="sm" disabled={searching} onclick={()=>shut=[...groupPaths(rows.map(x=>x.group)),'']}><ChevronsDownUp data-icon="inline-start"/>Collapse all</Button></div>
 {:else if writable}<p class="no-print label">No {word} groups yet. Press {isRack?'Rack':'Product'} group, name it (such as {isRack?'Front Counter':'Chain'}) and tick its {word}s.</p>{/if}
 {#each groups as g (g.path)}{@render group(g)}{:else}<p class="rounded-lg border px-4 py-12 text-center font-medium">No matching records</p>{/each}
</TableMenu>
