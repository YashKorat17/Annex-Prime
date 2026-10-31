<script lang="ts">
 import { Pencil } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Status from './Status.svelte';
 import { byProductGroup, grams, isLow, percent, stockTotal, type ERPRecord, type Kind } from '$lib/types';
 // The Group wise list. rows: the products or racks listed; records: this metal's products, so a rack shows only its lines of this metal.
 let {kind,rows,records,writable,racksOf,edit}: {kind:Kind;rows:ERPRecord[];records:ERPRecord[];writable:boolean;racksOf:(p:ERPRecord)=>{rack:ERPRecord;weightMg:number}[];edit:(group:string)=>void}=$props();
 let products=$derived(byProductGroup(kind==='products'?rows:[],p=>p.group));
 let onRacks=$derived(byProductGroup(kind==='racks'?rows.flatMap(rack=>rack.rackItems.flatMap(line=>{const product=records.find(p=>p.kind==='products'&&p.id===line.productId);return product?[{rack,line,product}]:[]})):[],x=>x.product.group));
 const count=(n:number,word:string)=>`${n} ${word}${n===1?'':'s'}`;
</script>
{#snippet head(name:string,detail:string,weightMg:number)}<div class="flex flex-wrap items-center justify-between gap-2 border-b bg-muted px-4 py-2.5"><div class="min-w-0"><h3 class="font-semibold">{name||'No group'}</h3><div class="label">{detail}</div></div><div class="flex items-center gap-3"><span class="font-semibold tabular-nums">{grams(weightMg)}</span>{#if writable&&name}<Button class="no-print" variant="outline" size="sm" onclick={()=>edit(name)}><Pencil data-icon="inline-start"/>Edit</Button>{/if}</div></div>{/snippet}
<div class="grid gap-4">
 {#if writable&&![...products,...onRacks].some(g=>g.name)}<p class="no-print label">No product groups yet. Press Product group, name it (such as Chain) and tick its products.</p>{/if}
 {#each products as g (g.name)}{@const low=g.rows.filter(isLow).length}<section class="min-w-0 rounded-lg border">
  {@render head(g.name,`${count(g.rows.length,'product')}${low?` · ${low} low`:''}`,g.rows.reduce((s,p)=>s+stockTotal(p),0))}
  <div class="overflow-x-auto px-2"><table class="data-table w-full"><thead><tr><th>Product</th><th>Stock by touch</th><th>Racks</th><th class="num">Total</th><th>Status</th></tr></thead><tbody>
   {#each g.rows as p (p.id)}<tr><td><a class="font-medium hover:underline" href={`/products/${p.id}`}>{p.name}</a><div class="label">{p.code}</div></td><td class="min-w-48">{#each p.stocks as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{percent(s.touchBps)} · {grams(s.weightMg)}</span>{:else}<span class="label">No stock</span>{/each}</td><td class="min-w-32">{#each racksOf(p) as x (x.rack.id)}<a class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums hover:underline" href={`/racks/${x.rack.id}`}>{x.rack.name} · {grams(x.weightMg)}</a>{:else}<span class="label">None</span>{/each}</td><td class="num">{grams(stockTotal(p))}</td><td>{#if isLow(p)}<Status value="low"/>{:else}<span class="label">In stock</span>{/if}</td></tr>{/each}
  </tbody></table></div>
 </section>{/each}
 {#each onRacks as g (g.name)}<section class="min-w-0 rounded-lg border">
  {@render head(g.name,`${count(new Set(g.rows.map(x=>x.rack.id)).size,'rack')} · ${count(new Set(g.rows.map(x=>x.product.id)).size,'product')}`,g.rows.reduce((s,x)=>s+x.line.weightMg,0))}
  <div class="overflow-x-auto px-2"><table class="data-table w-full"><thead><tr><th>Rack</th><th>Product</th><th>Touch</th><th class="num">Weight</th></tr></thead><tbody>
   {#each g.rows as x}<tr><td><a class="font-medium hover:underline" href={`/racks/${x.rack.id}`}>{x.rack.name}</a><div class="label">{x.rack.code}</div></td><td><a class="hover:underline" href={`/products/${x.product.id}`}>{x.product.name}</a><div class="label">{x.product.code}</div></td><td class="tabular-nums">{percent(x.line.touchBps)}</td><td class="num">{grams(x.line.weightMg)}</td></tr>{/each}
  </tbody></table></div>
 </section>{/each}
 {#if !products.length&&!onRacks.length}<p class="rounded-lg border px-4 py-12 text-center font-medium">{kind==='racks'?'No stock on these racks':'No matching records'}</p>{/if}
</div>
