<script lang="ts">
 import { Trash2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as ContextMenu from '$lib/components/ui/context-menu';
 import { api, type Reply } from '$lib/api';
 import { normalize, percent, qtyLabel, suggestTouches, touchTag, type ERPRecord, type RackItem } from '$lib/types';
 // A scanned rack's product lines to pick from, for a bill; or the rack itself, to store the next lines there. Every
 // product on the rack shows with each touch it holds here and that touch's weight (and pieces); the heaviest is marked.
 // Right-click (or long-press) a line to take it off: it leaves the rack and the product's stock, for stock that is gone
 // (broken, lost, sent back).
 let { rack, records, metal, onpick, onrack, close }: { rack: ERPRecord; records: ERPRecord[]; metal?: string; onpick: (productId: string, touchBps: number) => void; onrack: () => void; close: () => void } = $props();
 // The rack as the API answered the last removal, until the lists catch up.
 let fresh = $state<ERPRecord | undefined>();
 let shownRack = $derived(fresh && fresh.id === rack.id ? fresh : rack);
 let products = $derived(new Map(records.filter(p => p.kind === 'products').map(p => [p.id, p])));
 let items = $derived(shownRack.rackItems.filter(i => (i.weightMg > 0 || (i.pieces ?? 0) > 0) && (!metal || products.get(i.productId)?.metal === metal)));
 let picks = $derived(suggestTouches(items));
 // One group a product (its name as it is now), its touches heaviest first; the product holding most comes first.
 let groups = $derived.by(() => {
  const m = new Map<string, RackItem[]>();
  for (const i of picks.sorted) m.set(i.productId, [...(m.get(i.productId) ?? []), i]);
  return [...m.entries()].map(([id, lines]) => ({ id, name: products.get(id)?.name || lines[0].productName || 'Product', code: products.get(id)?.code ?? '', lines, mg: lines.reduce((t, l) => t + l.weightMg, 0), pcs: lines.reduce((t, l) => t + (l.pieces ?? 0), 0) }));
 });
 let busy = $state('');
 async function removeLine(i: RackItem) {
  const name = products.get(i.productId)?.name || i.productName, at = i.touchBps ? ` at ${percent(i.touchBps)}` : '';
  if (!confirm(`Remove ${qtyLabel(i.weightMg, i.pieces ?? 0)} of ${name}${at} from rack ${shownRack.name} and from stock?`)) return;
  busy = `${i.productId}:${i.touchBps}`;
  try { const r = await api<Reply<ERPRecord>>(`/records/racks/${shownRack.id}/stock`, 'POST', { productId: i.productId, touchBps: i.touchBps, weightMg: i.weightMg, pieces: i.pieces ?? 0, remove: true }); fresh = normalize(r.data); toast.success(r.message); }
  catch (e) { toast.error((e as Error).message); } finally { busy = ''; }
 }
</script>
<div class="grid gap-2 rounded-md border p-3">
 <div class="flex items-center justify-between gap-2"><strong translate="no">Rack {shownRack.name}</strong><Button type="button" variant="ghost" size="icon-sm" aria-label="Close rack" onclick={close}><X/></Button></div>
 {#each groups as g (g.id)}
  <div class="grid gap-1">
   <div class="flex items-baseline justify-between gap-2 text-sm"><span class="min-w-0 truncate font-medium" translate="no">{g.name}</span><span class="label shrink-0 tabular-nums">{g.code ? `${g.code} · ` : ''}{g.lines.length} {g.lines.length === 1 ? 'purity' : 'purities'} · {qtyLabel(g.mg, g.pcs)}</span></div>
   <div class="grid gap-1 sm:grid-cols-2">
    {#each g.lines as i (i.touchBps)}
     <ContextMenu.Root>
      <ContextMenu.Trigger class="block">
       <Button type="button" variant="outline" class="h-auto w-full justify-between gap-3 py-2 text-left" disabled={busy === `${i.productId}:${i.touchBps}`} title="Right-click or long-press to remove it" onclick={() => onpick(i.productId, i.touchBps)}>
        <span class="tabular-nums font-medium">{i.touchBps ? percent(i.touchBps) : 'Stock'}</span>
        <span class="label shrink-0 tabular-nums">{[qtyLabel(i.weightMg, i.pieces ?? 0), touchTag(picks, i)].filter(Boolean).join(' · ')}</span>
       </Button>
      </ContextMenu.Trigger>
      <ContextMenu.Content>
       <ContextMenu.Item onSelect={() => onpick(i.productId, i.touchBps)}>Add to the bill</ContextMenu.Item>
       <ContextMenu.Separator/>
       <ContextMenu.Item variant="destructive" onSelect={() => removeLine(i)}><Trash2/>Remove from rack and stock</ContextMenu.Item>
      </ContextMenu.Content>
     </ContextMenu.Root>
    {/each}
   </div>
  </div>
 {:else}<p class="label">No {metal ? metal.toLowerCase() + ' ' : ''}products on this rack.</p>{/each}
 <Button type="button" variant="ghost" size="sm" class="justify-self-start" onclick={onrack}>Store the next lines on {shownRack.name}</Button>
</div>
