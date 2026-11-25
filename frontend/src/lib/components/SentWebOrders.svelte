<script lang="ts">
 import { onMount } from 'svelte';
 import { ExternalLink, ShoppingBag } from '@lucide/svelte';
 import { api, type Reply } from '$lib/api';
 import { dateLabel, grams, money, type SentWebOrder } from '$lib/types';
 import Status from './Status.svelte';
 // Orders → Sent: the orders this company placed on other businesses' shopping links while signed in with its AnnexOne
 // account (backend weborders.go), each opening its tracking page.
 let rows=$state<SentWebOrder[]|null>(null);let error=$state('');
 onMount(()=>{api<Reply<SentWebOrder[]>>('/web-orders/sent').then(r=>rows=r.data).catch(e=>error=(e as Error).message)});
</script>

<section class="mt-6 grid gap-2" aria-label="Orders placed on other shops">
 <div><h3 class="flex items-center gap-2 font-semibold"><ShoppingBag class="size-4"/>Placed on other shops</h3><p class="label">Orders you placed on other businesses’ shopping links, signed in with AnnexOne.</p></div>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>
 {:else if !rows}<p class="label">Loading…</p>
 {:else if !rows.length}<p class="label rounded-lg border px-4 py-6 text-center">None yet. On another business’s shop, choose Sign in with AnnexOne to order as your business.</p>
 {:else}<ul class="grid gap-2 md:grid-cols-2">{#each rows as o (o.track)}<li><a href={`/t/${o.track}`} target="_blank" rel="noopener" class="grid gap-1.5 rounded-lg border bg-white px-3 py-2.5 hover:bg-muted/60">
  <div class="flex flex-wrap items-center justify-between gap-2"><span class="flex min-w-0 items-center gap-2 font-medium"><span class="truncate">{o.code}</span><ExternalLink class="size-3.5 shrink-0 text-muted-foreground"/></span><Status value={o.status}/></div>
  <div class="flex flex-wrap items-center justify-between gap-2 text-sm"><span class="min-w-0 truncate"><span translate="no">{o.seller}</span><span class="label"> · {o.linkName} · {dateLabel(o.createdAt)}</span></span>
   <span class="tabular-nums">{o.kind==='retail'?money(o.totalPaise):grams(o.weightMg)}{#if o.paidPaise}<span class="label"> · paid {money(o.paidPaise)}</span>{/if}</span></div>
 </a></li>{/each}</ul>{/if}
</section>
