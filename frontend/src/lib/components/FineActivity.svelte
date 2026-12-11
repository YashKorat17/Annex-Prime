<script lang="ts">
 import { Clock } from '@lucide/svelte';
 import { api } from '$lib/api';
 import { grams, signedGrams, type Kind } from '$lib/types';
 import Owed from './Owed.svelte';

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
  fallbackFineMg = 0,
  docFineAt = '',
  refreshKey = '',
  onLiveFine,
 }: {
  kind: Kind;
  id: string;
  metal: string;
  fallbackFineMg?: number;
  docFineAt?: string;
  refreshKey?: string;
  onLiveFine?: (fineMg: number) => void;
 } = $props();

 let history = $state<FineHistory | null>(null);
 let loading = $state(false);

 const when = (at?: string) => {
  if (!at) return '';
  const d = new Date(at);
  if (Number.isNaN(d.getTime())) return '';
  return new Intl.DateTimeFormat('en-IN', { day: '2-digit', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }).format(d);
 };

 $effect(() => {
  const k = kind, rid = id, m = metal, _rev = refreshKey;
  if (!rid || !m || !['customers', 'invoices', 'payments'].includes(k)) {
   history = null;
   return;
  }
  let gone = false;
  loading = true;
  api<{ data: FineHistory }>(`/records/${k}/${encodeURIComponent(rid)}/history?metal=${encodeURIComponent(m)}`)
   .then(res => {
    if (gone) return;
    history = res.data ?? null;
    if (history) onLiveFine?.(history.currentFineMg);
   })
   .catch(() => {
    if (!gone) history = null;
   })
   .finally(() => {
    if (!gone) loading = false;
   });
  return () => { gone = true; };
 });

 let currentFineMg = $derived(history ? history.currentFineMg : fallbackFineMg);
 let fineAtText = $derived(when(history?.fineAt));
 let docAtText = $derived(when(docFineAt || history?.docFineAt));
</script>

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
 {/if}
</div>
