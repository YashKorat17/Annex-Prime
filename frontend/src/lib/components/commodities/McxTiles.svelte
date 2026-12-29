<script lang="ts">
 import { fit } from '$lib/fit';
 import { dateLabel } from '$lib/types';
 import { mcxPer } from '$lib/mcx';
 import type { MCXPrices } from '$lib/api';
 // Gold and Silver MCX futures, each a tile: the price in the unit MCX quotes it (Gold a 10 grams, Silver a kilogram) with
 // the other units under it, the day's change and the contract it follows (root's default, the same for every company). The
 // API sends both a kilogram (mcx.rs), so each figure is that price for its grams. detail adds the day's open, high, low
 // and the previous close (the Alt+R rates window).
 let {mcx,detail=false}:{mcx:MCXPrices;detail?:boolean}=$props();
 const metals=$derived([
  {name:'Gold',q:mcx.gold,dot:'gold',g:10,unit:'10 g',also:[[1000,'kg'],[1,'g']] as const},
  {name:'Silver',q:mcx.silver,dot:'silver',g:1000,unit:'kg',also:[[10,'10 g'],[1,'g']] as const},
 ]);
</script>

<div class="grid gap-4 sm:grid-cols-2">
 {#each metals as {name,q,dot,g,unit,also} (name)}
  {const chg=$derived(Number(q.change))}
  <div class="min-w-0 rounded-2xl border p-3.5">
   <div class="flex items-center justify-between gap-2"><span class="flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wide"><span class={['metal-dot',dot]}></span>{name} (MCX)</span><span class="label text-xs">Expiry: <strong class="text-black">{dateLabel(q.expiry)}</strong></span></div>
   <div {@attach fit} class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{mcxPer(q.lastPrice,g)}<span class="label ml-1 text-sm font-normal">/ {unit}</span></div>
   <div class="label tabular-nums text-sm">{also.map(([n,u])=>`${mcxPer(q.lastPrice,n)} / ${u}`).join(' · ')}</div>
   <div class="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs">
    <span class={['tabular-nums',chg>0?'text-green-700':chg<0?'text-red-700':'label']}>{chg>0?'+':chg<0?'−':''}{mcxPer(String(Math.abs(chg)),g)} / {unit} ({q.perChange}%)</span>
    {#if q.lastupdTime}<span class="label">Updated: {q.lastupdTime}</span>{/if}
   </div>
   {#if detail}
    <!-- One row each: a crore figure beside another did not fit half a tile. -->
    <dl class="mt-2 grid gap-y-1 border-t pt-2 text-xs tabular-nums">
     {#each [['Open',q.open],['High',q.high],['Low',q.low],['Previous close',q.prevClose]] as [k,v] (k)}<div class="flex min-w-0 justify-between gap-2"><dt class="label">{k} / {unit}</dt><dd class="font-medium [overflow-wrap:anywhere]">{mcxPer(v,g)}</dd></div>{/each}
    </dl>
   {/if}
  </div>
 {/each}
</div>
