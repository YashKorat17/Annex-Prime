<script lang="ts">
 import { ArrowLeft, BadgeCheck, Eye, Gem, MapPin, Pause, Pencil, Play, SearchCheck, ShieldCheck, ShoppingBag, ShoppingCart, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import { Magnifier } from '$lib/components/ui/magnifier';
 import Stars from './Stars.svelte';
 import { imageUrl, openListing, placeOrder, removeListing, saveListing, verifyListing } from './api';
 import { count, day, grams, money, percent } from './format';
 import { at, unitLabel, unitPaise, type ListingPage, type ShopHost, type Variant } from './types';
 // One listing: its photos, variants with what each costs, ordering (another business's listing), the seller's own controls, root's badge,
 // and the ratings of received orders.
 let {host,id}:{host:ShopHost;id:string}=$props();
 let page=$state<ListingPage|null>(null);let error=$state('');let photo=$state(0);let busy=$state(false);
 let qty=$state<Record<string,number|undefined>>({});let note=$state('');let removing=$state(false);
 async function load(){error='';try{page=await openListing(id);photo=0}catch(e){error=(e as Error).message}}
 $effect(()=>{void id;host.news();void load()});
 let l=$derived(page?.listing);
 let lines=$derived(l?l.variants.filter(v=>(qty[v.id]??0)>0).map(v=>({v,qty:Math.round(qty[v.id]!)})):[]);
 // Each line is priced at the tier its quantity reaches, as the API prices the order.
 let total=$derived(lines.reduce((s,x)=>s+unitPaise(at(x.v,x.qty))*x.qty,0));
 let onRequest=$derived(lines.some(x=>!unitPaise(at(x.v,x.qty))));
 const rateText=(v:Pick<Variant,'ratePaise'|'rateUnit'|'touchBps'>)=>`${money(v.ratePaise)} / ${unitLabel(v.rateUnit)}${v.touchBps&&v.rateUnit!=='pc'?' fine':''}`;
 let canOrder=$derived(!!l&&!page?.mine&&host.canBuy&&l.active);
 async function order(e:SubmitEvent){e.preventDefault();if(!l)return;if(!lines.length){toast.error('Enter how many of a variant you want');return}
  for(const x of lines)if(x.qty<Math.max(1,x.v.minQty)){toast.error(`${x.v.name}: order at least ${Math.max(1,x.v.minQty)}`);return}
  busy=true;try{const r=await placeOrder(l.id,lines.map(x=>({variantId:x.v.id,qty:x.qty})),note.trim());toast.success(r.message,{action:{label:'Your orders',onClick:()=>host.navigate('/shop?tab=buying')}});qty={};note=''}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function pause(){if(!l)return;busy=true;try{const r=await saveListing(l.id,{title:l.title,description:l.description,blocks:l.blocks??[],category:l.category,metal:l.metal,images:l.images,variants:l.variants,productId:l.productId,active:!l.active});toast.success(r.message);await load()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 async function remove(){if(!l)return;busy=true;try{toast.success((await removeListing(l.id)).message);host.navigate('/shop?tab=selling')}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 async function verify(){if(!l)return;busy=true;try{toast.success((await verifyListing(l.id,!l.verified)).message);await load()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<div class="grid gap-5">
 <Button variant="ghost" size="sm" class="justify-self-start" href="/shop"><ArrowLeft data-icon="inline-start"/>AnnexOne Shop</Button>
 {#if error}<div class="grid justify-items-center gap-2 rounded-xl border border-dashed py-14 text-center"><p class="font-medium">{error}</p><Button variant="outline" href="/shop">Back to the shop</Button></div>
 {:else if !l}<p class="label py-14 text-center">Loading…</p>
 {:else}
  <div class="grid gap-6 lg:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]">
   <div class="grid content-start gap-2">
    <div class="relative aspect-square overflow-hidden rounded-2xl border bg-muted">
     {#if l.images[photo]}{#key l.images[photo]}<Magnifier src={imageUrl(l.images[photo])} alt={`${l.title}, photo ${photo+1}`} class="size-full"/>{/key}{:else}<div class="grid size-full place-items-center text-muted-foreground/40"><Gem class="size-16"/></div>{/if}
     {#if l.verified}<span class="absolute top-3 left-3 inline-flex items-center gap-1.5 rounded-full bg-black/85 px-3 py-1 text-xs font-semibold text-white"><BadgeCheck class="size-4 text-sky-300"/>Verified by AnnexOne</span>{/if}
    </div>
    {#if l.images.length>1}<div class="flex gap-2 overflow-x-auto">{#each l.images as img,i (img)}<button type="button" class={['size-16 shrink-0 overflow-hidden rounded-lg border-2',i===photo?'border-black':'border-transparent opacity-70 hover:opacity-100']} aria-label={`Photo ${i+1}`} onclick={()=>photo=i}><img src={imageUrl(img,true)} alt="" loading="lazy" class="size-full object-cover"/></button>{/each}</div>{/if}
   </div>

   <div class="grid content-start gap-4">
    <div class="grid gap-1.5">
     <p class="label">{[l.category,l.metal].filter(Boolean).join(' · ')}</p>
     <h2 class="text-2xl font-semibold tracking-tight break-words">{l.title}</h2>
     <p class="label inline-flex items-center gap-1"><MapPin class="size-3.5"/>{l.sellerName}{l.sellerCity?` · ${l.sellerCity}`:''}</p>
     <div class="flex flex-wrap items-center gap-x-4 gap-y-1 pt-1 text-sm">
      <span class="inline-flex items-center gap-1.5">{#if l.stats.ratings}<Stars value={l.average}/><span class="font-medium">{l.average.toFixed(1)}</span><span class="label">({count(l.stats.ratings,'rating')})</span>{:else}<span class="label">No ratings yet</span>{/if}</span>
      <span class="label inline-flex items-center gap-1"><ShoppingBag class="size-3.5"/>{count(l.stats.orders,'order')}</span>
      <span class="label inline-flex items-center gap-1"><Eye class="size-3.5"/>{count(l.stats.views,'view')}</span>
      <span class="label inline-flex items-center gap-1"><SearchCheck class="size-3.5"/>{count(l.stats.searches,'search','searches')}</span>
     </div>
    </div>
    {#if !l.active}<p class="rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-sm">Paused: only you see this listing.</p>{/if}
    {#if page?.mine||host.root}<div class="flex flex-wrap gap-2">
     {#if page?.mine}<Button size="sm" variant="outline" href={`/shop/${l.id}/edit`}><Pencil data-icon="inline-start"/>Edit</Button>
      <Button size="sm" variant="outline" disabled={busy} onclick={pause}>{#if l.active}<Pause data-icon="inline-start"/>Pause{:else}<Play data-icon="inline-start"/>Put back on the shop{/if}</Button>
      {#if !removing}<Button size="sm" variant="ghost" class="text-destructive" onclick={()=>removing=true}><Trash2 data-icon="inline-start"/>Remove</Button>
      {:else}<Button size="sm" variant="destructive" disabled={busy} onclick={remove}>Take it off the shop</Button><Button size="sm" variant="ghost" onclick={()=>removing=false}>Keep it</Button>{/if}{/if}
     {#if host.root}<Button size="sm" variant={l.verified?'outline':'default'} disabled={busy} onclick={verify}><ShieldCheck data-icon="inline-start"/>{l.verified?'Remove Verified badge':'Give Verified badge'}</Button>{/if}
    </div>{/if}

    <form class="grid gap-3 rounded-xl border p-4" onsubmit={order}>
     <h3 class="font-semibold">{canOrder?'Choose variants and quantities':'Variants'}</h3>
     <div class="overflow-x-auto"><table class="data-table w-full text-sm"><thead><tr><th>Variant</th><th class="num">Touch + wastage</th><th class="num">Weight</th><th class="num">Price a piece</th>{#if canOrder}<th class="num">Pieces</th>{/if}</tr></thead><tbody>
      {#each l.variants as v (v.id)}{@const q=Math.round(qty[v.id]??0)}{@const cur=at(v,Math.max(q,1,v.minQty))}{@const unit=unitPaise(cur)}<tr class={v.inStock?'':'opacity-60'}>
       <td><span class="font-medium">{v.name}</span>{#if !v.inStock}<span class="label"> · made to order</span>{/if}{#if v.minQty>1}<span class="label"> · at least {v.minQty}</span>{/if}</td>
       <td class="num tabular-nums">{v.touchBps?`${percent(v.touchBps)}${cur.wastageBps?` + ${percent(cur.wastageBps)}`:''}`:'—'}</td>
       <td class="num tabular-nums">{v.weightMg?grams(v.weightMg):v.rateUnit==='pc'?'—':'Weighed on order'}</td>
       <td class="num tabular-nums"><span class="font-medium">{unit?money(unit):'On request'}</span>{#if !v.pricePaise&&cur.ratePaise}<div class="label text-xs">{rateText(cur)}</div>{/if}</td>
       {#if canOrder}<td class="num"><Input class="ml-auto w-20 text-right" type="number" min="0" step="1" aria-label={`Pieces of ${v.name}`} bind:value={qty[v.id]}/></td>{/if}
      </tr>{/each}
     </tbody></table></div>
     {#each l.variants.filter(v=>v.tiers?.length) as v (v.id)}{@const steps=[{minQty:Math.max(1,v.minQty)},...(v.tiers??[])]}{@const q=Math.round(qty[v.id]??0)}<div class="grid gap-1 rounded-lg bg-muted/50 p-3 text-sm">
      <p class="font-medium">{v.name}: order more, pay less</p>
      <ul class="flex flex-wrap gap-2">{#each steps as t (t.minQty)}{@const tv=at(v,t.minQty)}{@const p=unitPaise(tv)}{@const reached=q>=t.minQty&&!steps.some(o=>o.minQty>t.minQty&&o.minQty<=q)}
       <li class={['rounded-md border bg-white px-2.5 py-1.5 dark:bg-card',reached&&'border-black ring-1 ring-black']}><span class="font-semibold tabular-nums">{t.minQty}+ pcs</span><span class="label"> · {v.touchBps?`wastage ${percent(tv.wastageBps)} · `:''}{rateText(tv)}{p?` · ${money(p)} a piece`:''}</span></li>{/each}</ul>
     </div>{/each}
     {#if canOrder}
      <Textarea aria-label="Note for the seller" maxlength={1000} rows={2} placeholder="A note for the seller: size, finish, delivery…" bind:value={note}/>
      <div class="flex flex-wrap items-center justify-between gap-3">
       <div><div class="label text-xs">Order total</div><div class="text-xl font-semibold tabular-nums">{lines.length?(onRequest?'Seller confirms the price':money(total)):'—'}</div></div>
       <Button type="submit" disabled={busy||!lines.length}><ShoppingCart data-icon="inline-start"/>{busy?'Sending…':'Place order'}</Button>
      </div>
     {:else if !page?.mine&&!host.canBuy}<p class="label">Your role does not allow ordering. Ask your company's owner.</p>{/if}
    </form>
    {#if l.blocks?.length}<section class="grid gap-3"><h3 class="font-semibold">About this product</h3>
     {#each l.blocks as b,i (i)}{#if b.image}<div class={['grid items-start gap-3',b.text&&'sm:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]']}><img src={imageUrl(b.image)} alt="" loading="lazy" class="w-full rounded-xl border object-cover"/>{#if b.text}<p class="whitespace-pre-wrap text-sm leading-relaxed">{b.text}</p>{/if}</div>
     {:else}<p class="whitespace-pre-wrap text-sm leading-relaxed">{b.text}</p>{/if}{/each}</section>
    {:else if l.description}<section class="grid gap-1"><h3 class="font-semibold">About this product</h3><p class="whitespace-pre-wrap text-sm leading-relaxed">{l.description}</p></section>{/if}
   </div>
  </div>

  <section class="grid gap-3">
   <h3 class="font-semibold">Ratings from buyers</h3>
   {#each page?.ratings??[] as r (r.id)}<article class="grid gap-1 rounded-xl border p-4"><div class="flex flex-wrap items-center justify-between gap-2"><span class="inline-flex items-center gap-2"><Stars value={r.stars}/><span class="font-medium">{r.buyerName}</span></span><span class="label text-xs">{day(r.at)}</span></div>{#if r.text}<p class="text-sm whitespace-pre-wrap">{r.text}</p>{/if}</article>
   {:else}<p class="label">No ratings yet. Businesses that ordered and received it can rate it from their orders.</p>{/each}
  </section>
 {/if}
</div>
