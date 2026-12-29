<script lang="ts" module>
 export interface RefillTemp { rackId: string; rackName: string; rackCode?: string; touchBps: number; weightMg: number; pieces: number }
 export interface RefillShort { touchBps: number; markWeightMg: number; markPieces: number; nowWeightMg: number; nowPieces: number; shortWeightMg: number; shortPieces: number }
 export interface RefillProduct { productId: string; productName: string; productCode?: string; holds: { touchBps: number; weightMg: number; pieces: number }[]; short: RefillShort[]; temps: RefillTemp[] }
 /** One rack's refills (GET /records/racks/{id}/refill): each product it holds or was sold out of, with every temporary rack's stock of it. */
 export interface RackRefillInfo { low: boolean; limitMg: number; products: RefillProduct[] }
</script>
<script lang="ts">
 import { ArrowRightLeft, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { api, type Reply } from '$lib/api';
 import { grams, percent, qtyLabel, refillRangeBps, settingsOf, type ERPRecord } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import RefillDialog, { type RefillTarget } from './RefillDialog.svelte';
 // A rack's refills from temporary racks, on its own page, in two places. view 'low' stands above everything once the whole rack is
 // at or under its low weight: a line for each product sold down since the rack was last full, with the temporary racks holding it
 // at the same or a near touch; when none is near, the product decides and every touch of it is offered. view 'all' is the Re-fill
 // tab, there at any time: product by product, all the temporary stock of what this rack holds. onall opens that tab.
 let {store,rack,info,view,writable,imit,onall}:{store:WorkspaceStore;rack:ERPRecord;info:RackRefillInfo;view:'low'|'all';writable:boolean;imit:boolean;onall?:()=>void}=$props();
 let range=$derived(refillRangeBps(settingsOf(store.company)));let target=$state<RefillTarget|null>(null);let busy=$state('');let open=$state<string[]>([]);
 const near=(a:number,b:number)=>Math.abs(a-b)<=range;
 const byTouch=(temps:RefillTemp[],touch:number)=>[...temps].sort((a,b)=>Math.abs(a.touchBps-touch)-Math.abs(b.touchBps-touch)||b.weightMg-a.weightMg||b.pieces-a.pieces);
 let rows=$derived(info.products.flatMap(p=>p.short.map(s=>{const all=byTouch(p.temps,s.touchBps),close=all.filter(t=>near(t.touchBps,s.touchBps));return{key:`${p.productId}:${s.touchBps}`,p,s,temps:close.length?close:all,close:!!close.length}})).sort((a,b)=>Number(!!b.temps.length)-Number(!!a.temps.length)||b.s.shortWeightMg-a.s.shortWeightMg));
 let products=$derived([...info.products].sort((a,b)=>Number(!!b.temps.length)-Number(!!a.temps.length)||Number(!!b.short.length)-Number(!!a.short.length)||a.productName.localeCompare(b.productName)));
 let anyTemp=$derived(info.products.some(p=>p.temps.length));
 // Names are read live from the records in memory, so one renamed since shows its new name.
 const live=(id:string,was:string,none:string)=>store.near.find(r=>r.id===id)?.name||was||none;
 // The line of this rack a temporary line fills: the one asked for, else the nearest one that is short, else its own touch.
 function refill(p:RefillProduct,t:RefillTemp,asked?:RefillShort){
  const line=asked??[...p.short].filter(s=>near(s.touchBps,t.touchBps)).sort((a,b)=>Math.abs(a.touchBps-t.touchBps)-Math.abs(b.touchBps-t.touchBps))[0];
  target={rackId:rack.id,rackName:rack.name,productId:p.productId,productName:live(p.productId,p.productName,'Product'),touchBps:line?.touchBps??t.touchBps,fromRackId:t.rackId,fromRackName:live(t.rackId,t.rackName,'Rack'),fromTouchBps:t.touchBps,fromWeightMg:t.weightMg,fromPieces:t.pieces,shortWeightMg:line?.shortWeightMg??0,shortPieces:line?.shortPieces??0,metal:rack.metal};
 }
 async function dismiss(p:RefillProduct,s:RefillShort){busy=`${p.productId}:${s.touchBps}`;try{const r=await store.after(api<Reply>(`/records/racks/${rack.id}/refill`,'POST',{productId:p.productId,touchBps:s.touchBps,dismiss:true}));toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{busy=''}}
</script>

{#snippet from(key:string,p:RefillProduct,temps:RefillTemp[],line?:RefillShort)}
 <ul class="grid gap-1.5">{#each open.includes(key)?temps:temps.slice(0,5) as t (t.rackId+':'+t.touchBps)}
  <li class="flex flex-wrap items-center justify-between gap-2 rounded-md bg-muted/50 px-2.5 py-1.5 text-sm">
   <span class="min-w-0 tabular-nums"><a class="font-medium hover:underline" href={`/racks/${t.rackId}`} translate="no">{live(t.rackId,t.rackName,'Rack')}</a> <span class="label">· {qtyLabel(t.weightMg,t.pieces)}{!imit&&t.touchBps?` at ${percent(t.touchBps)}`:''}</span>{#if line&&!imit&&t.touchBps!==line.touchBps}<span class="ml-1 rounded bg-amber-500/15 px-1.5 py-0.5 text-xs text-amber-700">{near(t.touchBps,line.touchBps)?'nearest purity':'other purity'}</span>{/if}</span>
   {#if writable}<Button size="sm" disabled={!!busy} onclick={()=>refill(p,t,line)}><ArrowRightLeft data-icon="inline-start"/>Refill</Button>{/if}
  </li>{/each}</ul>
 {#if temps.length>5&&!open.includes(key)}<Button variant="link" size="sm" class="justify-self-start px-0" onclick={()=>open=[...open,key]}>Show {temps.length-5} more</Button>{/if}
{/snippet}

{#if view==='low'}
 {#if info.low&&(rows.length||anyTemp)}<section class="no-print grid gap-3 rounded-lg border border-amber-500/40 bg-amber-500/5 p-4" aria-label="Refill this rack">
  <div class="flex flex-wrap items-baseline justify-between gap-2"><h3 class="font-medium">To refill</h3><span class="label">This rack is at or under {grams(info.limitMg)}. Product stock stays the same.</span></div>
  {#if rows.length}<ul class="grid gap-3">{#each rows as x (x.key)}<li class="grid gap-2 rounded-md border bg-background p-2.5">
   <div class="flex items-start justify-between gap-2">
    <div class="min-w-0"><div class="truncate text-sm"><a class="font-medium hover:underline" href={`/products/${x.p.productId}`} translate="no">{live(x.p.productId,x.p.productName,'Product')}</a>{!imit&&x.s.touchBps?` · ${percent(x.s.touchBps)}`:''}</div>
     <div class="label tabular-nums">Holds {qtyLabel(x.s.nowWeightMg,x.s.nowPieces)} of {qtyLabel(x.s.markWeightMg,x.s.markPieces)} · <span class="font-medium text-amber-700">short {qtyLabel(x.s.shortWeightMg,x.s.shortPieces)}</span></div></div>
    {#if writable}<Button size="icon-sm" variant="ghost" disabled={!!busy} aria-label={`Dismiss the refill of ${live(x.p.productId,x.p.productName,'Product')}`} title="Take this line as full" onclick={()=>dismiss(x.p,x.s)}><X/></Button>{/if}
   </div>
   {#if x.temps.length}{#if !x.close}<p class="label text-xs">No temporary rack has it within ±{percent(range)}, so any purity of the product is offered.</p>{/if}{@render from(x.key,x.p,x.temps,x.s)}{:else}<p class="label text-sm">No temporary rack holds this product.</p>{/if}
  </li>{/each}</ul>{/if}
  {#if onall&&anyTemp}<Button variant={rows.length?'link':'outline'} size="sm" class={['justify-self-start',rows.length&&'px-0']} onclick={onall}>{rows.length?'All refills, product by product':'Temporary racks hold its products: see the refills'}</Button>{/if}
 </section>{/if}
{:else}
 <div class="grid gap-3">
  <p class="label">Everything the temporary racks hold of this rack’s products, at any purity. {info.limitMg?`The refills also show on top of this page, and on the Racks page, once the whole rack is at or under ${grams(info.limitMg)}.`:'Give the rack a low weight (Edit) to be told when it needs a refill.'} Product stock stays the same.</p>
  {#each products as p (p.productId)}<section class="grid gap-2 rounded-lg border p-3">
   <div class="min-w-0"><div class="truncate"><a class="font-medium hover:underline" href={`/products/${p.productId}`} translate="no">{live(p.productId,p.productName,'Product')}</a>{#if p.productCode}<span class="label" translate="no"> · {p.productCode}</span>{/if}</div>
    <div class="label tabular-nums">{p.holds.length?`On this rack: ${p.holds.map(h=>`${!imit&&h.touchBps?`${percent(h.touchBps)} · `:''}${qtyLabel(h.weightMg,h.pieces)}`).join(', ')}`:'None on this rack now'}{#if p.short.length} · <span class="font-medium text-amber-700">short {p.short.map(s=>`${qtyLabel(s.shortWeightMg,s.shortPieces)}${!imit&&s.touchBps?` at ${percent(s.touchBps)}`:''}`).join(', ')}</span>{/if}</div></div>
   {#if p.temps.length}{@render from(p.productId,p,p.temps)}{:else}<p class="label text-sm">No temporary rack holds this product.</p>{/if}
  </section>{:else}<p class="label rounded-lg border px-3 py-10 text-center">This rack has held no products yet, so there is nothing to refill.</p>{/each}
 </div>
{/if}
<RefillDialog {store} {target} onclose={()=>target=null}/>
