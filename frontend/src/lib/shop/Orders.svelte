<script lang="ts">
 import { Check, Gem, PackageCheck, Star, Truck, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import Stars from './Stars.svelte';
 import { imageUrl, moveOrder, orders, rateOrder } from './api';
 import { day, grams, money, percent } from './format';
 import { buyerMoves, moveLabels, sellerMoves, statusLabels, type Order, type OrderStatus, type ShopHost } from './types';
 // Orders this business placed (buying) or received (selling), newest first, with what each side may do next. A buyer rates an order once it
 // has come; the rating goes on the listing.
 let {host,side}:{host:ShopHost;side:'buying'|'selling'}=$props();
 let rows=$state<Order[]>([]);let loading=$state(true);let error=$state('');let busy=$state('');let filter=$state<'open'|'all'>('open');
 // Turning one down or cancelling it asks why; rating asks for stars and a few words.
 let asking=$state<{id:string;status:OrderStatus}|null>(null);let reason=$state('');let rating=$state('');let stars=$state(0);let review=$state('');
 async function load(){error='';try{rows=await orders(side)}catch(e){error=(e as Error).message}finally{loading=false}}
 $effect(()=>{void side;host.news();void load()});
 const done=(s:OrderStatus)=>s==='received'||s==='rejected'||s==='cancelled';
 let shown=$derived(filter==='open'?rows.filter(o=>!done(o.status)||(side==='buying'&&o.status==='received'&&!o.rated)):rows);
 const may=(o:Order)=>(side==='selling'?(host.canSell?sellerMoves[o.status]:undefined):(host.canBuy?buyerMoves[o.status]:undefined))??[];
 const icons:Partial<Record<OrderStatus,typeof Check>>={accepted:Check,shipped:Truck,received:PackageCheck,rejected:X,cancelled:X};
 const tone:Record<OrderStatus,string>={placed:'bg-sky-100 text-sky-900',accepted:'bg-indigo-100 text-indigo-900',shipped:'bg-amber-100 text-amber-900',received:'bg-emerald-100 text-emerald-900',rejected:'bg-red-100 text-red-900',cancelled:'bg-muted text-muted-foreground'};
 async function move(o:Order,status:OrderStatus,why=''){if((status==='rejected'||status==='cancelled')&&asking?.id!==o.id){asking={id:o.id,status};reason='';return}
  busy=o.id;try{const r=await moveOrder(o.id,status,why);rows=rows.map(x=>x.id===o.id?r.data:x);toast.success(r.message);asking=null}catch(e){toast.error((e as Error).message)}finally{busy=''}}
 async function rate(e:SubmitEvent){e.preventDefault();const id=rating;if(!id)return;if(stars<1){toast.error('Pick 1 to 5 stars');return}busy=id
  try{const r=await rateOrder(id,stars,review.trim());rows=rows.map(x=>x.id===id?r.data:x);toast.success(r.message);rating=''}catch(err){toast.error((err as Error).message)}finally{busy=''}}
</script>

<div class="grid gap-3">
 <div class="flex flex-wrap items-center justify-between gap-2"><h3 class="font-semibold">{side==='buying'?'Orders you placed':'Orders for your listings'}</h3>
  <div class="inline-flex rounded-md border p-0.5 text-sm" role="group" aria-label="Which orders">{#each [['open','Open'],['all','All']] as [v,label] (v)}<button type="button" class={['rounded px-3 py-1',filter===v?'bg-black text-white':'text-muted-foreground']} onclick={()=>filter=v as 'open'|'all'}>{label}</button>{/each}</div></div>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 {#if loading}<p class="label py-8 text-center">Loading orders…</p>
 {:else if !shown.length}<p class="label rounded-xl border border-dashed py-10 text-center">{filter==='open'?'No open orders.':'No orders yet.'}{side==='buying'?' Order from any listing on the shop.':''}</p>
 {:else}
  <ul class="grid gap-3">{#each shown as o (o.id)}{@const other=side==='buying'?o.sellerName:`${o.buyerName}${o.buyerCity?` · ${o.buyerCity}`:''}`}
   <li class="grid gap-3 rounded-xl border p-4">
    <div class="flex flex-wrap items-start gap-3">
     <a href={`/shop/${o.listingId}`} class="size-14 shrink-0 overflow-hidden rounded-lg border bg-muted">{#if o.image}<img src={imageUrl(o.image)} alt="" class="size-full object-cover"/>{:else}<span class="grid size-full place-items-center text-muted-foreground/50"><Gem class="size-6"/></span>{/if}</a>
     <div class="grid min-w-0 flex-1 gap-0.5"><a href={`/shop/${o.listingId}`} class="truncate font-semibold hover:underline">{o.title}</a><p class="label text-xs">{o.code} · {day(o.createdAt)} · {side==='buying'?'from':'by'} {other}{o.placedBy?` (${o.placedBy})`:''}</p></div>
     <div class="grid justify-items-end gap-1"><span class={['rounded-full px-2.5 py-0.5 text-xs font-semibold',tone[o.status]]}>{statusLabels[o.status]}</span><span class="font-semibold tabular-nums">{o.totalPaise?money(o.totalPaise):'Price to confirm'}</span></div>
    </div>
    <table class="data-table w-full text-sm"><tbody>{#each o.lines as x (x.variantId)}<tr><td>{x.name}{x.touchBps?` · ${percent(x.touchBps)}${x.wastageBps?` + ${percent(x.wastageBps)}`:''}`:''}{x.weightMg?` · ${grams(x.weightMg)}`:''}</td><td class="num tabular-nums">{x.qty} × {x.unitPaise?money(x.unitPaise):'on request'}</td><td class="num tabular-nums font-medium">{x.amountPaise?money(x.amountPaise):'—'}</td></tr>{/each}</tbody></table>
    {#if o.note}<p class="rounded-md bg-muted px-3 py-2 text-sm"><span class="label">Note:</span> {o.note}</p>{/if}
    {#if o.reason}<p class="text-sm"><span class="label">{o.status==='cancelled'?'Cancelled because':'Turned down because'}:</span> {o.reason}</p>{/if}
    <ol class="flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground">{#each o.history as h,i (i)}<li>{statusLabels[h.status]} {day(h.at)}{h.by?` · ${h.by}`:''}</li>{/each}</ol>
    {#if asking?.id===o.id}
     <form class="grid gap-2 rounded-md border p-3" onsubmit={e=>{e.preventDefault();if(asking)void move(o,asking.status,reason.trim())}}>
      <label class="field"><span class="label">Why? (the other side reads this)</span><Input maxlength={500} bind:value={reason} placeholder={asking.status==='rejected'?'Out of stock at this touch…':'Ordered by mistake…'}/></label>
      <div class="flex gap-2"><Button type="submit" size="sm" variant="destructive" disabled={busy===o.id}>{moveLabels[asking.status]}</Button><Button type="button" size="sm" variant="ghost" onclick={()=>asking=null}>Back</Button></div>
     </form>
    {:else if rating===o.id}
     <form class="grid gap-2 rounded-md border p-3" onsubmit={rate}>
      <div class="flex items-center gap-3"><span class="label">Your rating</span><Stars value={stars} size="size-6" pick={n=>stars=n}/></div>
      <Textarea maxlength={1000} rows={2} placeholder="How were the product, finish and delivery?" bind:value={review}/>
      <div class="flex gap-2"><Button type="submit" size="sm" disabled={busy===o.id||!stars}><Star data-icon="inline-start"/>Post rating</Button><Button type="button" size="sm" variant="ghost" onclick={()=>rating=''}>Not now</Button></div>
     </form>
    {:else}
     <div class="flex flex-wrap items-center gap-2">
      {#each may(o) as next (next)}{@const Icon=icons[next]??Check}<Button size="sm" variant={next==='rejected'||next==='cancelled'?'ghost':'default'} class={next==='rejected'||next==='cancelled'?'text-destructive':''} disabled={busy===o.id} onclick={()=>move(o,next)}><Icon data-icon="inline-start"/>{moveLabels[next]}</Button>{/each}
      {#if side==='buying'&&o.status==='received'}{#if o.rated}<span class="label inline-flex items-center gap-1.5 text-sm">You rated it <Stars value={o.rated}/></span>{:else if host.canBuy}<Button size="sm" variant="outline" onclick={()=>{rating=o.id;stars=0;review=''}}><Star data-icon="inline-start"/>Rate this order</Button>{/if}{/if}
     </div>
    {/if}
   </li>
  {/each}</ul>
 {/if}
</div>
