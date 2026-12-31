<script lang="ts">
 import { untrack } from 'svelte';
 import { Clock, History, RefreshCw } from '@lucide/svelte';
 import { api } from '$lib/api';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import { grams, signedGrams, type Kind } from '$lib/types';
 import Owed from '../general/Owed.svelte';

 type FineItem = {
  id: string;
  at: string;
  actor?: string;
  detail: string;
  beforeFineMg: number;
  afterFineMg: number;
  deltaFineMg: number;
 };
 type FineHistory = {
  currentFineMg: number;
  fineAt?: string;
  docFineAt?: string;
  items: FineItem[];
 };

 let {
  kind,
  id,
  metal,
  partyName = '',
  fallbackFineMg = 0,
  docFineAt = '',
  refreshKey = '',
  lazy = false,
  modalOpen = $bindable(false),
  shortcut = '',
  onLiveFine,
 }: {
  kind: Kind;
  id: string;
  metal: string;
  partyName?: string;
  fallbackFineMg?: number;
  docFineAt?: string;
  refreshKey?: string;
  lazy?: boolean;
  modalOpen?: boolean;
  shortcut?: string;
  onLiveFine?: (fineMg: number) => void;
 } = $props();

 let history = $state<FineHistory | null>(null);
 let loading = $state(false);
 let fetchedKey = $state('');

 const when = (at?: string) => {
  // A party whose fine never moved has no such time: the server's empty one is in year 1.
  if (!at || at.startsWith('0001')) return '';
  const d = new Date(at);
  if (Number.isNaN(d.getTime())) return '';
  return new Intl.DateTimeFormat('en-IN', { day: '2-digit', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }).format(d);
 };

 const baseKey = $derived(`${kind}:${id}:${metal}`);

 // Reset cached history when switching party/record/metal; if the modal is closed and rev changes, mark stale for next open.
 $effect(() => {
  const bk = baseKey;
  untrack(() => {
   if (fetchedKey && !fetchedKey.startsWith(bk + '|')) {
    history = null;
    fetchedKey = '';
   }
  });
 });
 $effect(() => {
  const rk = refreshKey;
  untrack(() => {
   if (lazy && !modalOpen && fetchedKey && !fetchedKey.endsWith('|' + rk)) {
    fetchedKey = '';
   }
  });
 });

 function loadHistory(force = false) {
  const k = kind, rid = id, m = metal, fullKey = `${baseKey}|${refreshKey}`;
  if (!rid || !m || !['customers', 'invoices', 'payments'].includes(k)) {
   history = null;
   fetchedKey = '';
   return;
  }
  if (!force && fetchedKey === fullKey) return;
  loading = true;
  api<{ data: FineHistory }>(`/records/${k}/${encodeURIComponent(rid)}/history?metal=${encodeURIComponent(m)}`)
   .then(res => {
    if (`${kind}:${id}:${metal}` !== `${k}:${rid}:${m}`) return;
    history = res.data ?? null;
    fetchedKey = fullKey;
    if (history && history.currentFineMg !== fallbackFineMg) onLiveFine?.(history.currentFineMg);
   })
   .catch(() => {
    if (`${kind}:${id}:${metal}` === `${k}:${rid}:${m}`) history = null;
   })
   .finally(() => {
    if (`${kind}:${id}:${metal}` === `${k}:${rid}:${m}`) loading = false;
   });
 }

 // Eager mode (detail views) loads right away; lazy mode (invoice/payment form) fetches once when the modal opens or button is clicked.
 $effect(() => {
  const k = kind, rid = id, m = metal, _rev = refreshKey;
  if (lazy) return;
  if (!rid || !m || !['customers', 'invoices', 'payments'].includes(k)) {
   history = null;
   return;
  }
  untrack(() => loadHistory(true));
 });

 $effect(() => {
  if (!lazy || !modalOpen) return;
  const fullKey = `${baseKey}|${refreshKey}`;
  untrack(() => {
   if (fetchedKey !== fullKey && !loading) loadHistory(false);
  });
 });

 function openModal() {
  modalOpen = true;
  loadHistory(false);
 }

 let currentFineMg = $derived(history ? history.currentFineMg : fallbackFineMg);
 let fineAtText = $derived(when(history?.fineAt));
 let docAtText = $derived(when(docFineAt || history?.docFineAt));
</script>

{#snippet changesList()}
 {#if history?.items?.length}
  <div class="grid gap-1.5 border-t pt-2">
   <div class="label text-xs font-medium uppercase tracking-wide">Last {history.items.length} fine {history.items.length === 1 ? 'change' : 'changes'}</div>
   {#each history.items as item (item.id)}
    <div class="rounded border bg-muted/40 px-2.5 py-1.5 text-xs">
     <div class="flex flex-wrap items-center justify-between gap-1.5">
      <span class="font-medium break-all text-foreground">{item.detail || 'Fine update'}</span>
      <span class="label shrink-0">{when(item.at)}</span>
     </div>
     <div class="mt-0.5 flex flex-wrap items-center gap-x-2 text-muted-foreground">
      <span>Before <strong class="font-medium text-foreground">{grams(item.beforeFineMg)}</strong></span>
      <span>·</span>
      <span class={item.deltaFineMg > 0 ? 'text-emerald-700 font-medium' : item.deltaFineMg < 0 ? 'text-red-700 font-medium' : ''}>{signedGrams(item.deltaFineMg)}</span>
      <span>→</span>
      <span>After <strong class="font-semibold text-foreground">{grams(item.afterFineMg)}</strong></span>
     </div>
    </div>
   {/each}
  </div>
 {:else if loading}
  <div class="label border-t pt-2 text-xs">Loading recent fine history…</div>
 {:else if lazy && fetchedKey}
  <div class="label border-t pt-2 text-xs">No recent fine changes recorded.</div>
 {/if}
{/snippet}

<div class="grid gap-2.5 rounded-md border bg-background p-3 text-sm tabular-nums">
 <div class="flex flex-wrap items-start justify-between gap-2">
  <div class="min-w-0">
   <div class="label flex items-center gap-1.5 font-medium uppercase tracking-wide">
    <Clock class="size-3.5"/>Current fine ({metal.toLowerCase()})
   </div>
   {#if fineAtText}
    <div class="label text-xs">As of {fineAtText}</div>
   {/if}
   {#if docAtText && docAtText !== fineAtText}
    <div class="label text-xs">Saved here {docAtText}</div>
   {/if}
  </div>
  <Owed value={currentFineMg} format={grams}/>
 </div>

 {#if lazy}
  <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-2">
   <Button type="button" size="sm" variant="outline" class="h-7 text-xs" onclick={openModal}>
    <History class="size-3.5"/>See previous fine{#if shortcut}<kbd class="ml-1 rounded border bg-muted px-1 py-0 text-[10px] font-medium">{shortcut}</kbd>{/if}
   </Button>
   {#if history?.items?.length}
    <span class="label text-xs">{history.items.length} loaded</span>
   {/if}
  </div>
 {:else}
  {@render changesList()}
 {/if}
</div>

{#if lazy}
 <Dialog.Root bind:open={modalOpen}>
  <Dialog.Content class="max-h-[90vh] overflow-y-auto sm:max-w-lg">
   <Dialog.Header>
    <Dialog.Title class="flex items-center gap-2"><History class="size-4"/>{partyName ? `${partyName} · ` : ''}Fine ({metal.toLowerCase()})</Dialog.Title>
    <Dialog.Description>Live current fine and recent fine changes (loaded only when opened).</Dialog.Description>
   </Dialog.Header>
   <div class="grid gap-3 text-sm tabular-nums">
    <div class="flex flex-wrap items-start justify-between gap-2 rounded-md border bg-muted/30 p-3">
     <div class="min-w-0">
      <div class="label flex items-center gap-1.5 font-medium uppercase tracking-wide"><Clock class="size-3.5"/>Current fine ({metal.toLowerCase()})</div>
      {#if fineAtText}<div class="label text-xs">As of {fineAtText}</div>{/if}
      {#if docAtText && docAtText !== fineAtText}<div class="label text-xs">Saved here {docAtText}</div>{/if}
     </div>
     <Owed value={currentFineMg} format={grams}/>
    </div>
    {@render changesList()}
    {#if !history && !loading}
     <Button type="button" size="sm" variant="outline" onclick={() => loadHistory(true)}><History class="size-3.5"/>See previous fine</Button>
    {/if}
   </div>
   <Dialog.Footer class="flex-wrap justify-between gap-2 sm:justify-between">
    <Button type="button" size="sm" variant="outline" disabled={loading} onclick={() => loadHistory(true)}><RefreshCw class={['size-3.5', loading && 'animate-spin']}/>{loading ? 'Loading…' : 'See previous fine'}</Button>
    <Button type="button" size="sm" onclick={() => modalOpen = false}>Close</Button>
   </Dialog.Footer>
  </Dialog.Content>
 </Dialog.Root>
{/if}
