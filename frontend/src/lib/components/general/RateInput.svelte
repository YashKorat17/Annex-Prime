<script lang="ts">
 import type { Snippet } from 'svelte';
 import type { HTMLInputAttributes } from 'svelte/elements';
 import { ChevronsUpDown } from '@lucide/svelte';
 import { Input } from '$lib/components/ui/input';
 import { cn } from '$lib/utils';
 import { keepRateUnit, rateUnits, type RateUnit } from '$lib/rateunit.svelte';
 // A rate by weight, typed a gram or a kilogram (v1.84): the switch at the end of the box says which, and this device
 // remembers it. value is always in the box's own unit (unit: ₹ a gram, or ₹ a kg for a bill of a metal weighed in kg), as
 // the server takes nothing else; a rate typed in the other unit is turned into it, rounded to places decimals, and shown
 // beside the label exactly as it will be saved. Switching never changes the rate, only how it is read.
 // unit null: the rate is not by weight (₹ a piece), so the box is a plain one. name: sent with its form in the own unit.
 // On a bill's line (data-line-rate) Tab passes the switch by, as lines are entered from the keyboard.
 // label draws the whole field, with extra after its text; without one the caller names the box (aria-label).
 type Props = Omit<HTMLInputAttributes, 'value' | 'type' | 'step' | 'name' | 'class' | 'list' | 'files'> & {
  value?: number; unit?: RateUnit | null; places?: number; name?: string; class?: string; fieldClass?: string; list?: string; label?: string; extra?: Snippet;
 };
 let { value = $bindable(), unit = 'g', places = 3, name, class: className = '', fieldClass = '', list, label = '', extra, onfocus, onblur, ...rest }: Props = $props();
 let typedIn = $derived(unit ? rateUnits[unit] : null);
 let turned = $derived(!!unit && typedIn !== unit);
 const own = (text: string) => { const n = Number(text); return text.trim() === '' || !Number.isFinite(n) ? undefined : !turned ? n : Number((typedIn === 'kg' ? n / 1000 : n * 1000).toFixed(places)); };
 const inTyped = (v?: number) => v === undefined || v === null || Number.isNaN(v) ? '' : String(!turned ? v : Number((typedIn === 'kg' ? v * 1000 : v / 1000).toFixed(6)));
 // While someone types, the box keeps their own digits (75000.4 stays so, though it is saved as ₹75 a gram); left, it shows
 // the rate as it is kept. A rate set by something else meanwhile (a product picked, a suggestion) wins over the digits.
 let typed = $state.raw<{ text: string; value?: number } | null>(null);
 let shown = $derived(typed && Object.is(typed.value, value) ? typed.text : inTyped(value));
 function take(text: string) { value = own(text); typed = { text, value }; }
 const plain = new Intl.NumberFormat('en-IN', { maximumFractionDigits: 4 });
 let note = $derived(turned && value ? `= ₹${plain.format(value)} / ${unit}` : '');
 function flip() { if (!unit) return; typed = null; keepRateUnit(unit, typedIn === 'g' ? 'kg' : 'g'); }
</script>
{#snippet box()}
 <span class="relative block w-full">
  <Input {...rest} type="number" inputmode="decimal" step="any" list={turned ? undefined : list} class={cn(unit && 'pr-14', className)} value={shown} oninput={e => take(e.currentTarget.value)} {onfocus} onblur={e => { if (turned) typed = null; onblur?.(e); }}/>
  {#if unit}<button type="button" tabindex={'data-line-rate' in rest ? -1 : undefined} disabled={!!rest.disabled} class="text-muted-foreground hover:text-foreground focus-visible:ring-ring/50 absolute inset-y-0 right-0 flex items-center gap-0.5 rounded-md px-2 text-xs font-medium outline-none focus-visible:ring-3 disabled:opacity-50" aria-label={`Rate per ${typedIn}. Type it per ${typedIn === 'g' ? 'kg' : 'g'} instead`} title={`Type the rate per ${typedIn === 'g' ? 'kg' : 'gram'}`} onclick={flip}>/ {typedIn}<ChevronsUpDown class="size-3"/></button>{/if}
  {#if name}<input type="hidden" {name} value={value ?? ''}/>{/if}
 </span>
{/snippet}
{#if label}
 <label class={cn('field', fieldClass)}><span class={['label flex items-center justify-between gap-x-2', extra && 'flex-wrap gap-y-0.5']}><span>{label}</span>{#if note}<span class="truncate text-xs tabular-nums" title={note}>{note}</span>{/if}{@render extra?.()}</span>{@render box()}</label>
{:else}
 <span class="grid min-w-0 gap-0.5">{@render box()}{#if note}<span class="label truncate text-right text-xs tabular-nums" title={note}>{note}</span>{/if}</span>
{/if}
