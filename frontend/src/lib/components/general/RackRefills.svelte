<script lang="ts">
 import { ArrowRightLeft, PackageCheck, PackagePlus, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { api, type Reply } from '$lib/api';
 import { percent, qtyLabel, refillRangeBps, settingsOf, type Metal } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import RefillDialog, { type RefillTarget } from './RefillDialog.svelte';
 // Refill from temporary racks: a normal rack remembers the most it held of each product line (its refill mark); a sale
 // or a trim leaves it short. Once the whole rack is at or under its low weight, the API suggests moving the shortfall from
 // a temporary rack with the same product at the same touch, or at the nearest within the company's nearest-touch range
 // (fromTouchBps, default ±3%); with none that near, from any touch of the product (near: false). more: how many other
 // temporary lines hold it, which the rack's own page lists (GET /records/racks/refill, Rust records_ext.rs). Refill shifts
 // it (product stock stays the same; a line emptied leaves its rack); Dismiss takes the line as full as it is.
 type Refill={rackId:string;rackName:string;rackCode:string;productId:string;productName?:string;productCode?:string;touchBps:number;markWeightMg:number;markPieces:number;nowWeightMg:number;nowPieces:number;shortWeightMg:number;shortPieces:number;fromRackId:string;fromRackName:string;fromRackCode?:string;fromTouchBps?:number;near:boolean;more:number;fromWeightMg:number;fromPieces:number;moveWeightMg:number;movePieces:number;metal:string};
 // Stock on no rack at all (GET /records/racks/unracked): each product line holding more than every rack together, with
 // the rack that already keeps the most of that product; Place puts it there (product stock stays the same).
 type Loose={productId:string;productName:string;productCode:string;touchBps:number;stockWeightMg:number;stockPieces:number;freeWeightMg:number;freePieces:number;rackId:string;rackName:string;metal:string};
 // refillIds tells the Racks page which racks these suggestions are for, so it lists them first (v1.84). show: which of the two
 // is drawn, each in a tab of its own (v1.90), or '' for neither; counts: how many lines each has, for the tabs.
 let {store,metal,writable,query='',show,refillIds=$bindable([]),counts=$bindable({refill:0,loose:0})}:{store:WorkspaceStore;metal:Metal;writable:boolean;query?:string;show:''|'refill'|'loose';refillIds?:string[];counts?:{refill:number;loose:number}}=$props();
 let rows=$state<Refill[]>([]);let loose=$state<Loose[]>([]);let busy=$state('');let refillTarget=$state<RefillTarget|null>(null);let shown=$state(20);let shownLoose=$state(20);let loadErr=$state('');let looseErr=$state('');
 // Whether each list was answered yet: until then neither says it is empty.
 let asked=$state({refill:false,loose:false});
 // The rack each loose line goes to, as picked (else the suggested one).
 let target=$state<Record<string,string>>({});
 let rangeBps=$derived(refillRangeBps(settingsOf(store.company)));
 // Asked again whenever a rack, a product or the nearest-touch range changes, so the lists are always current.
 let stamp=$derived(`${rangeBps}|${store.records.filter(r=>r.kind==='racks'||r.kind==='products').map(r=>r.rev??r.id).join('|')}`);
 // The two lists arriving is no change: what was asked while they loaded stands, and is not asked twice.
 let listed=$derived(store.has(['racks','products']));
 let ask=0,before={metal:'',range:0,listed:false};
 $effect(()=>()=>{ask++});
 $effect(()=>{void stamp;const m=metal,arrived=listed&&!before.listed&&before.metal===m&&before.range===rangeBps;before={metal:m,range:rangeBps,listed};if(arrived)return;
  const n=++ask;loadErr='';looseErr='';
  api<Reply<Refill[]>>(`/records/racks/refill?metal=${encodeURIComponent(m)}`).then(r=>{if(n===ask){rows=r.data??[];refillIds=[...new Set(rows.map(x=>x.rackId))];asked.refill=true}}).catch(e=>{if(n===ask){rows=[];refillIds=[];asked.refill=true;loadErr=(e as Error).message||'Could not load refill suggestions'}});
  api<Reply<Loose[]>>(`/records/racks/unracked?metal=${encodeURIComponent(m)}`).then(r=>{if(n===ask){loose=r.data??[];asked.loose=true}}).catch(e=>{if(n===ask){loose=[];asked.loose=true;looseErr=(e as Error).message||'Could not load the stock on no rack'}});
  });
 $effect(()=>{counts={refill:rows.length,loose:loose.length}});
 // Names are read live from the products and racks, so a product renamed since shows its new name here.
 let byId=$derived(new Map(store.records.filter(r=>r.kind==='products'||r.kind==='racks').map(r=>[r.id,r])));
 const productName=(id:string,was?:string)=>byId.get(id)?.name||was||'Product';
 const rackName=(id:string,was:string)=>byId.get(id)?.name||was;
 // Searching on the Racks page narrows both lists to the lines that match.
 let words=$derived(query.trim().toLowerCase().split(/\s+/).filter(Boolean));
 const matches=(text:string)=>!words.length||words.every(w=>text.includes(w));
 let visibleRows=$derived(words.length?rows.filter(x=>matches(`${rackName(x.rackId,x.rackName)} ${x.rackCode??''} ${rackName(x.fromRackId,x.fromRackName)} ${x.fromRackCode??''} ${productName(x.productId,x.productName)} ${x.productCode??''}`.toLowerCase())):rows);
 let visibleLoose=$derived(words.length?loose.filter(x=>matches(`${productName(x.productId,x.productName)} ${x.productCode??''} ${x.rackId?rackName(x.rackId,x.rackName):''}`.toLowerCase())):loose);
 let racks=$derived(store.records.filter(r=>r.kind==='racks'&&r.metal===metal&&!r.is_delete&&!r.box).sort((a,b)=>a.name.localeCompare(b.name)));
 const key=(x:Refill)=>`${x.rackId}:${x.productId}:${x.touchBps}`;
 const looseKey=(x:Loose)=>`${x.productId}:${x.touchBps}`;
 const fromTouch=(x:Refill)=>x.fromTouchBps??x.touchBps;
 const openRefill=(x:Refill)=>{refillTarget={rackId:x.rackId,rackName:rackName(x.rackId,x.rackName),productId:x.productId,productName:productName(x.productId,x.productName),touchBps:x.touchBps,fromRackId:x.fromRackId,fromRackName:rackName(x.fromRackId,x.fromRackName),fromTouchBps:fromTouch(x),fromWeightMg:x.fromWeightMg,fromPieces:x.fromPieces,shortWeightMg:x.shortWeightMg,shortPieces:x.shortPieces,metal:x.metal}};
 async function dismiss(x:Refill){busy=key(x);try{const r=await store.after(api<Reply>(`/records/racks/${x.rackId}/refill`,'POST',{productId:x.productId,touchBps:x.touchBps,dismiss:true}));toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{busy=''}}
 async function place(x:Loose){const to=target[looseKey(x)]||x.rackId;if(!to){toast.error('Choose a rack');return}
  busy=looseKey(x);try{const r=await store.after(api<Reply>(`/records/racks/${to}/stock`,'POST',{productId:x.productId,touchBps:x.touchBps,weightMg:x.freeWeightMg,pieces:x.freePieces,keepStock:true}));toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{busy=''}}
</script>

{#snippet none(title:string,text:string)}<div class="no-print mt-4 grid justify-items-center gap-1 rounded-2xl border px-4 py-12 text-center"><p class="font-medium">{title}</p><p class="label max-w-prose">{text}</p></div>{/snippet}

{#if show}{const err=$derived(show==='refill'?loadErr:looseErr)}
{#if err}<p class="no-print mt-4 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2 text-sm text-destructive">{err}</p>
{:else if !asked[show]}<div class="mt-4 grid gap-2" aria-label="Loading…">{#each {length:3} as _,i (i)}<Skeleton class="h-20 rounded-lg"/>{/each}</div>
{:else if show==='refill'&&!visibleRows.length}{@render none(words.length?'No refill matches':'Nothing to refill','When a rack sells down to its low weight and a temporary rack holds its products, the refill shows here. A rack that is not low yet has its refills on its own page, under Re-fill.')}
{:else if show==='loose'&&!visibleLoose.length}{@render none(words.length?'No stock matches':'All stock is on a rack','Products in stock but on no rack, temporary rack or box show here, to be placed.')}{/if}
{/if}

{#if show==='refill'&&visibleRows.length}
<section class="no-print mt-4 grid gap-2 rounded-2xl border border-amber-500/40 bg-amber-500/5 p-3" aria-label="Refill from temporary racks">
 <div class="flex flex-wrap items-center justify-between gap-2">
  <h3 class="flex items-center gap-2 font-medium"><PackageCheck class="size-4"/>Refill from temporary racks <span class="label font-normal">· {visibleRows.length} line{visibleRows.length===1?'':'s'} on low racks; same product, nearest touch first (±{percent(rangeBps)}), product stock stays the same</span></h3>
 </div>
 <ul class="grid gap-2">
  {#each visibleRows.slice(0,shown) as x (key(x))}
   <li class="grid gap-2 rounded-md border bg-background p-2.5 sm:grid-cols-[1fr_auto] sm:items-center">
    <div class="min-w-0 text-sm">
     <div class="truncate"><a class="font-medium hover:underline" href={`/racks/${x.rackId}`} translate="no">{rackName(x.rackId,x.rackName)}</a> · <a class="hover:underline" href={`/products/${x.productId}`} translate="no">{productName(x.productId,x.productName)}</a>{x.touchBps?` · ${percent(x.touchBps)}`:''}</div>
     <div class="label tabular-nums">Holds {qtyLabel(x.nowWeightMg,x.nowPieces)} of {qtyLabel(x.markWeightMg,x.markPieces)} · short {qtyLabel(x.shortWeightMg,x.shortPieces)}</div>
     <div class="tabular-nums">Take from <a class="font-medium hover:underline" href={`/racks/${x.fromRackId}`} translate="no">{rackName(x.fromRackId,x.fromRackName)}</a> <span class="label">· it holds {qtyLabel(x.fromWeightMg,x.fromPieces)}{fromTouch(x)?` at ${percent(fromTouch(x))}`:''}</span>{#if fromTouch(x)!==x.touchBps}<span class="ml-1 rounded bg-amber-500/15 px-1.5 py-0.5 text-xs text-amber-700">{x.near?'nearest':'other'} touch: {percent(fromTouch(x))} for {percent(x.touchBps)}</span>{/if}{#if x.more}<a class="label ml-1 text-xs hover:underline" href={`/racks/${x.rackId}`}>{x.more} more to choose from</a>{/if}</div>
    </div>
    {#if writable}<div class="flex gap-2">
     <Button size="sm" disabled={!!busy} onclick={()=>openRefill(x)}><ArrowRightLeft data-icon="inline-start"/>Refill {qtyLabel(x.moveWeightMg,x.movePieces)}</Button>
     <Button size="sm" variant="ghost" disabled={!!busy} aria-label={`Dismiss the refill of ${rackName(x.rackId,x.rackName)}`} title="Take this line as full" onclick={()=>dismiss(x)}><X/></Button>
    </div>{/if}
   </li>
  {/each}
 </ul>
 {#if visibleRows.length>shown}<Button variant="link" size="sm" class="justify-self-start px-0" onclick={()=>shown+=10}>Show {Math.min(10,visibleRows.length-shown)} more</Button>{/if}
</section>
{/if}

{#if show==='loose'&&visibleLoose.length}
<section class="no-print mt-4 grid gap-2 rounded-2xl border border-sky-500/40 bg-sky-500/5 p-3" aria-label="Stock on no rack">
 <h3 class="flex items-center gap-2 font-medium"><PackagePlus class="size-4"/>Stock on no rack <span class="label font-normal">· {visibleLoose.length} product line{visibleLoose.length===1?'':'s'} in stock but on no rack, temporary rack or box</span></h3>
 <ul class="grid gap-2">
  {#each visibleLoose.slice(0,shownLoose) as x (looseKey(x))}
   <li class="grid gap-2 rounded-md border bg-background p-2.5 sm:grid-cols-[1fr_auto] sm:items-center">
    <div class="min-w-0 text-sm">
     <div class="truncate"><a class="font-medium hover:underline" href={`/products/${x.productId}`} translate="no">{productName(x.productId,x.productName)}</a>{x.touchBps?` · ${percent(x.touchBps)}`:''}</div>
     <div class="label tabular-nums">{qtyLabel(x.freeWeightMg,x.freePieces)} on no rack, of {qtyLabel(x.stockWeightMg,x.stockPieces)} in stock{#if x.rackId} · kept on <span translate="no">{rackName(x.rackId,x.rackName)}</span>{/if}</div>
    </div>
    {#if writable}<div class="flex items-center gap-2">
     <NativeSelect class="h-8 w-40" aria-label={`Rack for ${productName(x.productId,x.productName)}`} value={target[looseKey(x)]||x.rackId} onchange={e=>target[looseKey(x)]=(e.currentTarget as HTMLSelectElement).value}>
      <option value="">Choose a rack</option>
      {#each racks as k (k.id)}<option value={k.id}>{k.name}{k.temp?' (temporary)':''}</option>{/each}
     </NativeSelect>
     <Button size="sm" disabled={!!busy||!(target[looseKey(x)]||x.rackId)} onclick={()=>place(x)}>Place</Button>
    </div>{/if}
   </li>
  {/each}
 </ul>
 {#if visibleLoose.length>shownLoose}<Button variant="link" size="sm" class="justify-self-start px-0" onclick={()=>shownLoose+=10}>Show {Math.min(10,visibleLoose.length-shownLoose)} more</Button>{/if}
</section>
{/if}
<RefillDialog {store} target={refillTarget} onclose={()=>refillTarget=null}/>
