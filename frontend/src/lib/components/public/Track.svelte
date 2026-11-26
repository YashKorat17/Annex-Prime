<script lang="ts">
 import { onMount } from 'svelte';
 import { Check, RefreshCw, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { pub } from '$lib/api';
 import { dateLabel, grams, money, percent, type TrackedOrder } from '$lib/types';
 import Status from '../Status.svelte';
 import Closed from './Closed.svelte';
 import Steps from './shop/Steps.svelte';
 // An order's tracking page. It needs no sign-in and outlives its link, so the code in the address is the only key to it. An order
 // paid online comes back here from PhonePe: the page asks again until the payment is through, and offers to pay again when a try
 // failed. Payment links the business made for the order show here too.
 let {code}:{code:string}=$props();
 let order=$state<TrackedOrder|null>(null);let closed=$state('');let busy=$state(false);let paying=$state(false);
 const steps=[['Received','new'],['Accepted','open'],['In progress','in_progress'],['Ready','ready'],['Completed','completed']];
 async function load(){busy=true;try{order=(await pub<TrackedOrder>(`/orders/${code}`)).data;closed=''}catch(e){if(!order)closed=(e as Error).message}finally{busy=false}}
 // Waiting for PhonePe, the page asks every 5 seconds; otherwise once a minute.
 onMount(()=>{void load();let n=0;const timer=setInterval(()=>{n++;if(order?.pay?.state==='pending'&&order.status==='unpaid'||n%12===0)void load()},5000);return()=>clearInterval(timer)});
 async function pay(){paying=true;try{const r=await pub<{redirectUrl:string}>(`/orders/${code}/pay`,'POST',{});location.href=r.data.redirectUrl}catch(e){toast.error((e as Error).message);paying=false}}
 // The buyer calls off an order the business has not answered; one paid online gets its money back first.
 async function cancel(){if(!confirm('Cancel this order?'))return;busy=true;try{toast.success((await pub(`/orders/${code}/cancel`,'POST',{})).message);await load()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 const payWords:Record<string,string>={pending:'Waiting for your payment on PhonePe',paid:'Paid online',failed:'The payment did not go through',refunded:'Refunded to you on PhonePe'};
 let stopped=$derived(order?.status==='rejected'||order?.status==='cancelled'||order?.status==='expired');
 let retail=$derived(order?.kind==='retail');
 let reached=$derived(order?steps.findIndex(([,s])=>s===order!.status):-1);
 // Just placed (paying online comes back here from PhonePe): the shop's order steps show the order confirmed.
 let fresh=$derived(!!order&&Date.now()-new Date(order.createdAt).getTime()<30*60*1000&&!stopped);
</script>

<svelte:head><title>{order?`Order ${order.code} · ${order.seller.name}`:'Your order'}</title></svelte:head>
{#if closed}<Closed message={closed}/>
{:else if !order}<div class="grid min-h-dvh place-items-center"><span class="label">Loading…</span></div>
{:else}
<div class="min-h-dvh bg-muted/40 p-4 md:p-8">
 <div class="mx-auto grid max-w-xl gap-4">
  {#if fresh}<Steps at={3}/>{/if}
  <section class="grid gap-4 rounded-lg border bg-white p-4 md:p-6">
   <div class="flex items-start justify-between gap-3"><div class="min-w-0"><div class="label">{order.seller.name}</div><h1 class="text-xl font-semibold break-words">Order {order.code}</h1><div class="label">{order.name} · {dateLabel(order.createdAt)}{order.orderCode?` · ${order.orderCode}`:''}</div></div><Status value={order.status}/></div>
   {#if order.pay}<div class={['grid gap-2 rounded-md px-3 py-2',order.pay.state==='paid'?'bg-emerald-50 text-emerald-900':order.pay.state==='failed'?'bg-red-50 text-red-900':'bg-muted']}>
    <p class="flex flex-wrap items-center justify-between gap-2"><span class="font-medium">{payWords[order.pay.state]??order.pay.state}</span><span class="tabular-nums">{money(order.pay.amountPaise)}</span></p>
    {#if order.pay.at}<p class="label text-xs">{dateLabel(order.pay.at)}{order.pay.mode?` · ${order.pay.mode.replace(/_/g,' ').toLowerCase()}`:''}</p>{/if}
    {#if order.canPay&&order.pay.state!=='paid'&&order.pay.gateway!=='razorpay'}<Button disabled={paying} onclick={pay}><Wallet data-icon="inline-start"/>{paying?'Opening PhonePe…':order.pay.state==='failed'?'Try paying again':'Pay now'}</Button>{/if}
   </div>{/if}
   {#each order.payLinks??[] as l (l.token)}<a href={`/pay/${l.token}`} class="flex items-center justify-between gap-3 rounded-md border px-3 py-2 hover:bg-muted"><span class="flex items-center gap-2"><Wallet class="size-4"/>{l.status==='paid'?'Paid':'Pay'} {money(l.amountPaise)}</span><span class="label text-xs">{l.code}{l.status==='paid'?'':' · open'}</span></a>{/each}
   {#if stopped}<p class="rounded-md bg-muted px-3 py-2">{order.status==='rejected'?'The business could not accept this order.':order.status==='expired'?'This order was not paid in time.':'This order was cancelled.'}{#if order.reason} {order.reason}{/if}</p>
   {:else if order.status==='unpaid'}<p class="label">The business receives your order once it is paid.</p>
   {:else}<ol class="grid gap-3" aria-label="Order progress">{#each steps as [label],i (label)}<li class="flex items-center gap-3" aria-current={i===reached?'step':undefined}><span class={['grid size-6 shrink-0 place-items-center rounded-full border text-xs',i<=reached?'border-black bg-black text-white':'text-muted-foreground']}>{#if i<=reached}<Check class="size-3.5"/>{:else}{i+1}{/if}</span><span class={i===reached?'font-semibold':i<reached?'':'text-muted-foreground'}>{label}</span></li>{/each}</ol>{/if}
  </section>
  <section class="grid gap-2 rounded-lg border bg-white p-4 md:p-6"><h2 class="font-semibold">Items</h2>
   <ul class="grid gap-1">{#each order.lines as l,i (i)}<li class="flex justify-between gap-3 border-b py-1.5 last:border-0"><div class="min-w-0"><div class="break-words">{l.name}</div>{#if l.variant}<div class="label break-words">{l.variant}</div>{/if}{#if l.note}<div class="label break-words">{l.note}</div>{/if}</div>
    <div class="label shrink-0 text-right tabular-nums">{#if retail}{l.pieces} × {money(l.pricePaise??0)}<div class="font-medium text-black">{money(l.amountPaise??0)}</div>{:else}{grams(l.weightMg)}{l.touchBps?` · ${percent(l.touchBps)}`:''}{l.pieces?` · ${l.pieces} pcs`:''}{#if l.amountPaise}<div>about {money(l.amountPaise)}</div>{/if}{/if}</div></li>{/each}</ul>
   {#if order.totalPaise}<div class="sum-row border-t pt-2 font-semibold"><span>{retail?'Total':'Priced lines, about'}</span><span class="tabular-nums">{money(order.totalPaise)}</span></div>{/if}
   {#if order.note}<p class="label whitespace-pre-wrap">{order.note}</p>{/if}
  </section>
  <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground"><span>Questions? {order.seller.phone||order.seller.email||'Contact the business.'}</span><span class="flex items-center gap-2">{#if order.canCancel}<Button variant="ghost" size="sm" disabled={busy} onclick={cancel}>Cancel order</Button>{/if}<a href="/help" class="font-medium text-black hover:underline">Customer care</a><Button variant="outline" size="sm" disabled={busy} onclick={load}><RefreshCw data-icon="inline-start"/>Refresh</Button></span></div>
 </div>
</div>
{/if}
