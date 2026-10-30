<script lang="ts">
 import { X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { grams, percent, type ERPRecord } from '$lib/types';
 // A scanned rack's product lines to pick from, for a bill; or the rack itself, to store the next lines there.
 let { rack, records, metal, onpick, onrack, close }: { rack: ERPRecord; records: ERPRecord[]; metal?: string; onpick: (productId: string, touchBps: number) => void; onrack: () => void; close: () => void } = $props();
 let items = $derived(rack.rackItems.filter(i => !metal || records.find(p => p.id === i.productId)?.metal === metal));
</script>
<div class="grid gap-2 rounded-md border p-3">
 <div class="flex items-center justify-between gap-2"><strong>Rack {rack.name}</strong><Button type="button" variant="ghost" size="icon-sm" aria-label="Close rack" onclick={close}><X/></Button></div>
 {#each items as i}<Button type="button" variant="outline" class="h-auto justify-between gap-3 py-2 text-left" onclick={() => onpick(i.productId, i.touchBps)}><span class="min-w-0 truncate">{i.productName}</span><span class="label shrink-0 tabular-nums">{percent(i.touchBps)} · {grams(i.weightMg)}</span></Button>
 {:else}<p class="label">No {metal ? metal.toLowerCase() + ' ' : ''}products on this rack.</p>{/each}
 <Button type="button" variant="ghost" size="sm" class="justify-self-start" onclick={onrack}>Store the next lines on {rack.name}</Button>
</div>
