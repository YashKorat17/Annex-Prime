<script lang="ts">
 import { Calculator, ExternalLink } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Combobox from './Combobox.svelte';
 import Marginer from './Marginer.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { route, go } from '$lib/router.svelte';
 import { searchRecords } from '$lib/api';
 import { marginTotals, money, type ERPRecord } from '$lib/types';
 // The cost marginer's own page: choose a product of the metal the app works in (/marginer?product=<id>), then its cost estimates.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let products = $derived(store.view.filter(r => r.kind === 'products'));
 let chosen = $derived(route.query.get('product') ?? '');
 let product = $derived(products.find(p => p.id === chosen));
 const primary = (p: ERPRecord) => p.marginers?.find(m => m.primary) ?? p.marginers?.[0];
 let options = $derived(products.map(p => { const m = primary(p), t = m ? marginTotals(m) : null; return { value: p.id, label: p.name, hint: [p.code, p.category, t ? `cash ${money(t.cashBeforeGst)} · ${money(t.cashPrice)} with GST` : 'no estimate yet'].filter(Boolean).join(' · '), text: `${p.name} ${p.code} ${p.qrCode} ${p.category}`, exact: [p.qrCode, p.code] }; }));
 // Products with an estimate, for a quick start.
 let estimated = $derived(products.filter(p => p.marginers?.length).slice(0, 24));
 let pick = $state('');
 $effect(() => { pick = chosen; });
 const open = (id: string) => { if (id) go(`/marginer?product=${id}`); };
</script>
<div class="grid gap-4">
 <section class="grid gap-3 rounded-lg border bg-white p-4">
  <div class="flex flex-wrap items-end gap-3">
   <div class="field min-w-64 flex-1"><span class="label">Product ({store.metal})</span><Combobox label="Product" placeholder="Name, code or QR code" {options} search={q => searchRecords(q, 'products').then(rows => rows.map(x => x.id))} bind:value={pick} onchange={open}/></div>
   {#if product}<Button variant="outline" href={`/products/${product.id}`}><ExternalLink data-icon="inline-start"/>Open product</Button>{/if}
  </div>
  {#if !product}<p class="label">Cost estimates in versions: cost lines by weight or pieces in groups you arrange by dragging, material and other costs, and the cash and debit price with their margins, without and with GST. Changes save by themselves.</p>
   {#if estimated.length}<div class="flex flex-wrap gap-2">{#each estimated as p (p.id)}{@const t = marginTotals(primary(p)!)}<Button variant="outline" size="sm" class="h-auto py-1.5" title="Cash price with GST" onclick={() => open(p.id)}><Calculator data-icon="inline-start"/>{p.name}<span class="font-normal opacity-75">{money(t.cashPrice)}</span></Button>{/each}</div>{/if}
  {/if}
 </section>
 <!-- The product's marginer sits on the page itself: its parts are cards of their own. -->
 {#if product}{#key product.id}<section class="grid min-w-0 gap-3"><h2 class="text-lg font-semibold">{product.name} <span class="label text-sm font-normal">· {product.code}{product.category ? ` · ${product.category}` : ''}</span></h2><Marginer {product} records={store.records} {store} {writable}/></section>{/key}
 {:else if chosen}<p>This product was not found in {store.metal.toLowerCase()}. It may be of another metal or deleted.</p>{/if}
</div>
