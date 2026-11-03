<script lang="ts">
 import { onMount } from 'svelte';
 import { Check, RefreshCw } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { pub } from '$lib/api';
 import { dateLabel, grams, percent, type TrackedOrder } from '$lib/types';
 import Status from '../Status.svelte';
 import Closed from './Closed.svelte';
 // An order's tracking page. It needs no sign-in and outlives its link, so the code in the address is the only key to it.
 let {code}:{code:string}=$props();
 let order=$state<TrackedOrder|null>(null);let closed=$state('');let busy=$state(false);
 const steps=[['Received','new'],['Accepted','open'],['In progress','in_progress'],['Ready','ready'],['Completed','completed']];
 async function load(){busy=true;try{order=(await pub<TrackedOrder>(`/orders/${code}`)).data;closed=''}catch(e){if(!order)closed=(e as Error).message}finally{busy=false}}
 onMount(()=>{void load();const timer=setInterval(load,60000);return()=>clearInterval(timer)});
 let stopped=$derived(order?.status==='rejected'||order?.status==='cancelled');
 let reached=$derived(order?steps.findIndex(([,s])=>s===order!.status):-1);
</script>

<svelte:head><title>{order?`Order ${order.code} · ${order.seller.name}`:'Your order'}</title></svelte:head>
{#if closed}<Closed message={closed}/>
{:else if !order}<div class="grid min-h-dvh place-items-center"><span class="label">Loading…</span></div>
{:else}
<div class="min-h-dvh bg-muted/40 p-4 md:p-8">
 <div class="mx-auto grid max-w-xl gap-4">
  <section class="grid gap-4 rounded-lg border bg-white p-4 md:p-6">
   <div class="flex items-start justify-between gap-3"><div class="min-w-0"><div class="label">{order.seller.name}</div><h1 class="text-xl font-semibold break-words">Order {order.code}</h1><div class="label">{order.name} · {dateLabel(order.createdAt)}{order.orderCode?` · ${order.orderCode}`:''}</div></div><Status value={order.status}/></div>
   {#if stopped}<p class="rounded-md bg-muted px-3 py-2">{order.status==='rejected'?'The business could not accept this order.':'This order was cancelled.'}{#if order.reason} {order.reason}{/if}</p>
   {:else}<ol class="grid gap-3" aria-label="Order progress">{#each steps as [label],i (label)}<li class="flex items-center gap-3" aria-current={i===reached?'step':undefined}><span class={['grid size-6 shrink-0 place-items-center rounded-full border text-xs',i<=reached?'border-black bg-black text-white':'text-muted-foreground']}>{#if i<=reached}<Check class="size-3.5"/>{:else}{i+1}{/if}</span><span class={i===reached?'font-semibold':i<reached?'':'text-muted-foreground'}>{label}</span></li>{/each}</ol>{/if}
  </section>
  <section class="grid gap-2 rounded-lg border bg-white p-4 md:p-6"><h2 class="font-semibold">Items</h2>
   <ul class="grid gap-1">{#each order.lines as l,i (i)}<li class="flex justify-between gap-3 border-b py-1.5 last:border-0"><div class="min-w-0"><div class="break-words">{l.name}</div>{#if l.note}<div class="label break-words">{l.note}</div>{/if}</div><div class="label shrink-0 text-right tabular-nums">{grams(l.weightMg)}{l.touchBps?` · ${percent(l.touchBps)}`:''}{l.pieces?` · ${l.pieces} pcs`:''}</div></li>{/each}</ul>
   {#if order.note}<p class="label whitespace-pre-wrap">{order.note}</p>{/if}
  </section>
  <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground"><span>Questions? {order.seller.phone||order.seller.email||'Contact the business.'}</span><span class="flex items-center gap-2"><a href="/help" class="font-medium text-black hover:underline">Customer care</a><Button variant="outline" size="sm" disabled={busy} onclick={load}><RefreshCw data-icon="inline-start"/>Refresh</Button></span></div>
 </div>
</div>
{/if}
