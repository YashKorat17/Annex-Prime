<script lang="ts">
 import { ArrowRightLeft, PackageCheck, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { api, type Reply } from '$lib/api';
 import { percent, qtyLabel, type Metal } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Refill from temporary racks: a normal rack remembers the most it held of each product line (its refill mark); a sale
 // or a trim leaves it short. When a temporary rack holds the same product at the same touch, the API suggests moving
 // the shortfall from it (GET /records/racks/refill, Rust records_ext.rs). Refill shifts it (product stock stays the
 // same); Dismiss takes the rack as full as it is.
 type Refill={rackId:string;rackName:string;rackCode:string;productId:string;productName?:string;productCode?:string;touchBps:number;markWeightMg:number;markPieces:number;nowWeightMg:number;nowPieces:number;shortWeightMg:number;shortPieces:number;fromRackId:string;fromRackName:string;fromWeightMg:number;fromPieces:number;moveWeightMg:number;movePieces:number;metal:string};
 let {store,metal,writable}:{store:WorkspaceStore;metal:Metal;writable:boolean}=$props();
 let rows=$state<Refill[]>([]);let busy=$state('');let shown=$state(5);
 // Asked again whenever a rack changes (a sale, a shift, a refill), so the list is always what the racks hold now.
 let stamp=$derived(store.records.filter(r=>r.kind==='racks').map(r=>r.rev??r.id).join('|'));
 $effect(()=>{void stamp;const m=metal;let gone=false;
  api<Reply<Refill[]>>(`/records/racks/refill?metal=${encodeURIComponent(m)}`).then(r=>{if(!gone)rows=r.data??[]}).catch(()=>{if(!gone)rows=[]});
  return()=>{gone=true}});
 const key=(x:Refill)=>`${x.rackId}:${x.productId}:${x.touchBps}`;
 async function refill(x:Refill){busy=key(x);try{const r=await store.after(api<Reply>(`/records/racks/${x.rackId}/refill`,'POST',{fromRackId:x.fromRackId,productId:x.productId,touchBps:x.touchBps,weightMg:x.moveWeightMg,pieces:x.movePieces}));toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{busy=''}}
 async function dismiss(x:Refill){busy=key(x);try{const r=await store.after(api<Reply>(`/records/racks/${x.rackId}/refill`,'POST',{productId:x.productId,touchBps:x.touchBps,dismiss:true}));toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{busy=''}}
</script>

{#if rows.length}
<section class="no-print mb-4 grid gap-2 rounded-lg border border-amber-500/40 bg-amber-500/5 p-3" aria-label="Refill from temporary racks">
 <div class="flex flex-wrap items-center justify-between gap-2">
  <h3 class="flex items-center gap-2 font-medium"><PackageCheck class="size-4"/>Refill from temporary racks <span class="label font-normal">· {rows.length} line{rows.length===1?'':'s'} sold down; same product and touch, product stock stays the same</span></h3>
 </div>
 <ul class="grid gap-2">
  {#each rows.slice(0,shown) as x (key(x))}
   <li class="grid gap-2 rounded-md border bg-background p-2.5 sm:grid-cols-[1fr_auto] sm:items-center">
    <div class="min-w-0 text-sm">
     <div class="truncate"><a class="font-medium hover:underline" href={`/racks/${x.rackId}`} translate="no">{x.rackName}</a> · <a class="hover:underline" href={`/products/${x.productId}`} translate="no">{x.productName??'Product'}</a>{x.touchBps?` · ${percent(x.touchBps)}`:''}</div>
     <div class="label tabular-nums">Holds {qtyLabel(x.nowWeightMg,x.nowPieces)} of {qtyLabel(x.markWeightMg,x.markPieces)} · short {qtyLabel(x.shortWeightMg,x.shortPieces)} · <span translate="no">{x.fromRackName}</span> has {qtyLabel(x.fromWeightMg,x.fromPieces)}</div>
    </div>
    {#if writable}<div class="flex gap-2">
     <Button size="sm" disabled={!!busy} onclick={()=>refill(x)}><ArrowRightLeft data-icon="inline-start"/>Refill {qtyLabel(x.moveWeightMg,x.movePieces)}</Button>
     <Button size="sm" variant="ghost" disabled={!!busy} aria-label={`Dismiss the refill of ${x.rackName}`} title="Take this rack as full" onclick={()=>dismiss(x)}><X/></Button>
    </div>{/if}
   </li>
  {/each}
 </ul>
 {#if rows.length>shown}<Button variant="link" size="sm" class="justify-self-start px-0" onclick={()=>shown+=10}>Show {Math.min(10,rows.length-shown)} more</Button>{/if}
</section>
{/if}
