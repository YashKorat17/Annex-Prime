<script lang="ts">
 import { BadgeCheck, ExternalLink, Link2, Mail, MapPin, Phone, StickyNote, UserRound, Wallet } from '@lucide/svelte';
 import { api, type Reply } from '$lib/api';
 import { matchLabels, money, verifiedMatch, whenLabel, type LinkOrderInfo } from '$lib/types';
 // An order a shopping link brought (Link order), on its page: the web order it came from, who placed it and how they signed
 // in, where it goes, and its payment: paid online at checkout, by the payment links made for it, and what is still due.
 let {id}:{id:string}=$props();
 let w=$state<LinkOrderInfo|null>(null);let error=$state('');
 $effect(()=>{const order=id;w=null;error='';api<Reply<LinkOrderInfo>>(`/web-orders/of/${order}`).then(r=>{if(order===id)w=r.data}).catch(e=>error=(e as Error).message)});
 const payWords:Record<string,string>={paid:'Paid online on PhonePe',pending:'Online payment not made yet',failed:'Online payment failed',refunded:'Paid online, then refunded'};
 let due=$derived(w?Math.max(w.totalPaise-w.paidPaise,0):0);
 let where=$derived(w?[w.buyer.address,[w.buyer.city,w.buyer.state].filter(Boolean).join(', ')].filter(Boolean).join(', '):'');
</script>

{#if error}<p class="label">{error}</p>
{:else if w}
 <section class="grid gap-3 rounded-lg border p-3 md:p-4" aria-label="Link order">
  <div class="flex flex-wrap items-center justify-between gap-2">
   <div class="flex min-w-0 flex-wrap items-center gap-2"><span class="inline-flex items-center gap-1 rounded bg-black px-1.5 py-0.5 text-xs font-medium text-white"><Link2 class="size-3"/>Link order</span><span class="font-medium">{w.code}</span><span class="label">{w.linkName} · {whenLabel(w.createdAt)}</span></div>
   <a href={`/t/${w.track}`} target="_blank" rel="noopener" class="label inline-flex items-center gap-1 hover:text-black">Buyer’s tracking page<ExternalLink class="size-3.5"/></a>
  </div>
  <div class={['grid gap-2 rounded-md px-3 py-2 sm:grid-cols-3',w.paidPaise>0&&due===0?'bg-emerald-50 text-emerald-900':'bg-muted']}>
   <div><div class="label">Payment</div><div class="flex items-center gap-1.5 font-medium"><Wallet class="size-4 shrink-0"/>{w.paidPaise>0&&due===0?'Paid in full':w.pay?payWords[w.pay.state]??w.pay.state:w.paidPaise>0?'Part paid':'Not paid yet'}</div>{#if w.pay?.at}<div class="label">{whenLabel(w.pay.at)}{w.pay.mode?` · ${w.pay.mode.replace(/_/g,' ').toLowerCase()}`:''}{w.pay.ref?` · ${w.pay.ref}`:''}</div>{/if}</div>
   <div><div class="label">Paid</div><div class="font-semibold tabular-nums">{money(w.paidPaise)}</div>{#if w.totalPaise}<div class="label">of {money(w.totalPaise)}</div>{/if}</div>
   <div><div class="label">Due</div><div class={['font-semibold tabular-nums',due>0&&'text-destructive']}>{w.totalPaise?money(due):'Priced on the order'}</div></div>
  </div>
  <div class="grid gap-3 md:grid-cols-2">
   <div class="grid content-start gap-1.5 text-sm">
    <div class="label flex items-center gap-1.5"><UserRound class="size-3.5"/>Buyer</div>
    <div class="font-medium">{w.buyer.name}{w.buyer.business?` · ${w.buyer.business}`:''}</div>
    <a href={`tel:${w.buyer.phone}`} class="inline-flex items-center gap-1.5 hover:underline"><Phone class="size-3.5"/>{w.buyer.phone}</a>
    {#if w.buyer.email}<a href={`mailto:${w.buyer.email}`} class="inline-flex items-center gap-1.5 break-all hover:underline"><Mail class="size-3.5 shrink-0"/>{w.buyer.email}</a>{/if}
    {#if w.buyer.gstin}<div>GSTIN {w.buyer.gstin}</div>{/if}
    <div class="label flex items-center gap-1.5">{#if verifiedMatch(w.match)}<BadgeCheck class="size-3.5"/>{/if}{w.account?'Ordered with a shop account':w.match?matchLabels[w.match]??w.match:'New buyer'}{w.annexName?` · ${w.annexName}`:''}</div>
   </div>
   <div class="grid content-start gap-1.5 text-sm">
    <div class="label flex items-center gap-1.5"><MapPin class="size-3.5"/>Deliver to</div>
    {#if where}<p class="whitespace-pre-wrap">{where}</p><a href={`https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(where)}`} target="_blank" rel="noopener noreferrer" class="label inline-flex items-center gap-1 hover:text-black">Open in Maps<ExternalLink class="size-3"/></a>{:else}<p class="label">No address given.</p>{/if}
   </div>
  </div>
  {#if w.note}<p class="flex items-start gap-1.5 text-sm"><StickyNote class="mt-0.5 size-3.5 shrink-0"/><span class="whitespace-pre-wrap">{w.note}</span></p>{/if}
  {#if w.payLinks?.length}<div class="flex flex-wrap gap-1.5">{#each w.payLinks as l (l.code)}<span class="rounded-full border px-2 py-0.5 text-xs">{l.code} · {money(l.amountPaise)} · {l.status}</span>{/each}</div>{/if}
 </section>
{/if}
