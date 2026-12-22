<script lang="ts">
 import { Input } from '$lib/components/ui/input';
 import RateInput from './RateInput.svelte';
 import { flatRate, type RateBasis } from '$lib/types';
 // One side's rates on a process step, in its work template's unit (rateBasis): ₹ a gram, ₹ a piece, both at once (Wax), or ₹ for the
 // whole step on no template. gram holds the per-gram (or whole-step) rate, piece the per-piece one, in rupees. who: Customer or Employee.
 // compact: inputs only, stacked, for a table cell.
 let { basis, gram = $bindable(), piece = $bindable(), who, compact = false }: { basis: RateBasis; gram?: number; piece?: number; who: string; compact?: boolean } = $props();
 let flat = $derived(flatRate(basis));
</script>
{#if compact}
 <div class="grid justify-items-end gap-1">
  {#if flat || basis.grams}<label class="flex items-start gap-1"><span class="w-32"><RateInput class="h-8 text-right" unit={flat ? null : 'g'} min="0" aria-label={`${who} ${flat ? 'price' : 'rate by weight'}`} bind:value={gram} placeholder="0"/></span><span class="label w-9 pt-1.5 text-left">₹</span></label>{/if}
  {#if basis.pieces}<label class="flex items-center gap-1"><Input class="h-8 w-24 text-right" type="number" min="0" step="0.001" inputmode="decimal" aria-label={`${who} rate a piece`} bind:value={piece} placeholder="0"/><span class="label w-9 text-left">₹/pc</span></label>{/if}
 </div>
{:else}
 {#if flat || basis.grams}<RateInput label={`${who} ${flat ? 'price for the step (₹)' : 'rate (₹)'}`} unit={flat ? null : 'g'} min="0" bind:value={gram} placeholder="0"/>{/if}
 {#if basis.pieces}<label class="field"><span class="label">{who} rate (₹ a piece)</span><Input type="number" min="0" step="0.001" inputmode="decimal" bind:value={piece} placeholder="0"/></label>{/if}
{/if}
