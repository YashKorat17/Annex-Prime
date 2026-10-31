<script lang="ts">
 import { Pencil } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Status from './Status.svelte';
 import { byGroup, grams, isLow, percent, stockTotal, type ERPRecord, type Kind } from '$lib/types';
 // The Group wise list: the listed products or racks under their groups.
 let {kind,rows,writable,racksOf,edit}: {kind:Kind;rows:ERPRecord[];writable:boolean;racksOf:(p:ERPRecord)=>{rack:ERPRecord;weightMg:number}[];edit:(group:string)=>void}=$props();
 let isRack=$derived(kind==='racks');let word=$derived(isRack?'rack':'product');
 let groups=$derived(byGroup(rows,x=>x.group));
 const weightOf=(x:ERPRecord)=>isRack?x.weightMg:stockTotal(x);
</script>
<div class="grid gap-4">
 {#if writable&&!groups.some(g=>g.name)}<p class="no-print label">No {word} groups yet. Press {isRack?'Rack':'Product'} group, name it (such as {isRack?'Front Counter':'Chain'}) and tick its {word}s.</p>{/if}
 {#each groups as g (g.name)}{@const low=isRack?0:g.rows.filter(isLow).length}<section class="min-w-0 rounded-lg border">
  <div class="flex flex-wrap items-center justify-between gap-2 border-b bg-muted px-4 py-2.5"><div class="min-w-0"><h3 class="font-semibold">{g.name||'No group'}</h3><div class="label">{g.rows.length} {word}{g.rows.length===1?'':'s'}{low?` · ${low} low`:''}</div></div><div class="flex items-center gap-3"><span class="font-semibold tabular-nums">{grams(g.rows.reduce((s,x)=>s+weightOf(x),0))}</span>{#if writable&&g.name}<Button class="no-print" variant="outline" size="sm" onclick={()=>edit(g.name)}><Pencil data-icon="inline-start"/>Edit</Button>{/if}</div></div>
  <div class="overflow-x-auto px-2"><table class="data-table w-full">
   {#if isRack}<thead><tr><th>Rack</th><th>Products</th><th class="num">Weight</th></tr></thead><tbody>
    {#each g.rows as r (r.id)}<tr><td><a class="font-medium hover:underline" href={`/racks/${r.id}`}>{r.name}</a><div class="label">{r.code}</div></td><td class="min-w-48">{#each r.rackItems as i}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{i.productName} · {percent(i.touchBps)} · {grams(i.weightMg)}</span>{:else}<span class="label">Empty</span>{/each}</td><td class="num">{grams(r.weightMg)}</td></tr>{/each}
   </tbody>{:else}<thead><tr><th>Product</th><th>Stock by touch</th><th>Racks</th><th class="num">Total</th><th>Status</th></tr></thead><tbody>
    {#each g.rows as p (p.id)}<tr><td><a class="font-medium hover:underline" href={`/products/${p.id}`}>{p.name}</a><div class="label">{p.code}</div></td><td class="min-w-48">{#each p.stocks as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{percent(s.touchBps)} · {grams(s.weightMg)}</span>{:else}<span class="label">No stock</span>{/each}</td><td class="min-w-32">{#each racksOf(p) as x (x.rack.id)}<a class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums hover:underline" href={`/racks/${x.rack.id}`}>{x.rack.name} · {grams(x.weightMg)}</a>{:else}<span class="label">None</span>{/each}</td><td class="num">{grams(stockTotal(p))}</td><td>{#if isLow(p)}<Status value="low"/>{:else}<span class="label">In stock</span>{/if}</td></tr>{/each}
   </tbody>{/if}
  </table></div>
 </section>{:else}<p class="rounded-lg border px-4 py-12 text-center font-medium">No matching records</p>{/each}
</div>
