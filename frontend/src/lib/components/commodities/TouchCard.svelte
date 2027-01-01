<script lang="ts">
 import { ArrowRight, FlaskConical } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { viewImages } from '$lib/imageview.svelte';
 import { needPlaces, placeName } from '$lib/touch.svelte';
 import { dateLabel, grams, imageSrc, percent, type ERPRecord } from '$lib/types';
 // The samples an invoice's products were given for purity, on the invoice's page: where each is, what it weighed and what it found, with its
 // photos. The purities themselves are entered on the Purity Counter, which this leads to with only this invoice's samples.
 let {r,writable}:{r:ERPRecord;writable:boolean}=$props();
 let rows=$derived(r.lines.flatMap((l,at)=>(l.tests??[]).map((t,n)=>({key:t.id||`${at}/${n}`,l,t}))));
 let out=$derived(rows.filter(x=>!x.t.done).length);
 $effect(()=>{void needPlaces().catch(()=>{/* the samples show without their place's name */})});
</script>

<section class="no-print grid gap-3 rounded-lg border bg-muted/50 p-4" aria-label="Purity">
 <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
  <h3 class="flex items-center gap-2 font-semibold"><FlaskConical class="size-4"/>{out?`${out} sample${out===1?'':'s'} out for purity`:'Every purity has come'}</h3>
  {#if out&&writable}<Button size="sm" class="ml-auto" href={`/purity?invoice=${r.id}`}>Enter purity<ArrowRight data-icon="inline-end"/></Button>{/if}
 </div>
 {#if r.afterTouch&&out}<p class="label">This invoice is Pending. Once the last purity is entered it takes that purity and is confirmed by itself.</p>
 {:else if out&&rows.every(x=>x.t.done||x.t.stockOnly)}<p class="label">When a purity is entered, only the stock and the rack change to it. The invoice keeps its own.</p>
 {:else if out}<p class="label">{r.status==='draft'?'Each purity goes on its product when it is entered; the invoice stays Pending until you confirm it.':'When a purity is entered, the invoice, the balance, the stock and the rack change to it.'}</p>{/if}
 <ul class="grid gap-px overflow-hidden rounded-md border bg-border">
  {#each rows as {key,l,t} (key)}<li class="grid gap-x-4 gap-y-1 bg-card px-3 py-2.5 sm:grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_auto] sm:items-center">
   <div class="min-w-0"><div class="truncate font-medium" translate="no">{t.name?`${t.name} · `:''}{l.label||l.description}</div><div class="label"><span translate="no">{placeName(t.placeId)}</span> · {dateLabel(t.given)}{t.note?` · ${t.note}`:''}</div></div>
   <div class="flex min-w-0 flex-wrap items-center gap-2"><span class="label tabular-nums">{grams(t.weightMg)}</span><span class="label">{t.before?'Before Remove':'After Remove'}</span>{#if t.stockOnly}<span class="label">Only stock</span>{/if}
    {#each t.images??[] as id,i}<button type="button" class="size-9 cursor-zoom-in overflow-hidden rounded-md border" aria-label={`Photo ${i+1} full size`} onclick={()=>viewImages(t.images??[],i,l.description)}><img src={imageSrc(id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/></button>{/each}</div>
   <div class="text-base font-semibold tabular-nums sm:text-right">{#if !t.done}<span class="text-sm font-medium text-amber-800">Waiting</span>{:else if t.touchBps}<span class="text-emerald-700">{percent(t.touchBps)}</span>{:else}<span class="label">No purity</span>{/if}</div>
  </li>{/each}
 </ul>
</section>
