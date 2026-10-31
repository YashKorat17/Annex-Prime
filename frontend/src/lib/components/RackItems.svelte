<script lang="ts">
 import { X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { grams, percent, suggestTouches, touchTag, type ERPRecord } from '$lib/types';
 // A scanned rack's product lines to pick from, for a bill; or the rack itself, to store the next lines there.
 // A rack can hold many touches, so the latest, the heaviest and the next 3 show first.
 let { rack, records, metal, onpick, onrack, close }: { rack: ERPRecord; records: ERPRecord[]; metal?: string; onpick: (productId: string, touchBps: number) => void; onrack: () => void; close: () => void } = $props();
 let items = $derived(rack.rackItems.filter(i => !metal || records.find(p => p.id === i.productId)?.metal === metal));
 let picks = $derived(suggestTouches(items));
 let all = $state(false);
 let shown = $derived(all ? picks.sorted : picks.sorted.slice(0, picks.top));
</script>
<div class="grid gap-2 rounded-md border p-3">
 <div class="flex items-center justify-between gap-2"><strong>Rack {rack.name}</strong><Button type="button" variant="ghost" size="icon-sm" aria-label="Close rack" onclick={close}><X/></Button></div>
 {#each shown as i}<Button type="button" variant="outline" class="h-auto justify-between gap-3 py-2 text-left" onclick={() => onpick(i.productId, i.touchBps)}><span class="min-w-0 truncate">{i.productName}</span><span class="label shrink-0 tabular-nums">{[touchTag(picks, i), percent(i.touchBps), grams(i.weightMg)].filter(Boolean).join(' · ')}</span></Button>
 {:else}<p class="label">No {metal ? metal.toLowerCase() + ' ' : ''}products on this rack.</p>{/each}
 {#if picks.sorted.length > picks.top}<Button type="button" variant="ghost" size="sm" class="justify-self-start" onclick={() => all = !all}>{all ? 'Show fewer' : `Show all ${picks.sorted.length} lines`}</Button>{/if}
 <Button type="button" variant="ghost" size="sm" class="justify-self-start" onclick={onrack}>Store the next lines on {rack.name}</Button>
</div>
