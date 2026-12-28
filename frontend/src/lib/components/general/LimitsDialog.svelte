<script lang="ts">
 import { untrack } from 'svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { amountOf, fineOf, fromUnit, grams, limitsTitle, money, plays, toUnit, unitOf, unitStep, type ERPRecord, type Metal, settingsOf } from '$lib/types';
 // The limits of a customer or vendor, set from their own page: how much they may owe you, how much you may owe them, by their type.
 // Money covers every metal; fine is the working metal's own, and the other metals' stay as they are.
 let { store, party, metal, imit, onclose }: { store: WorkspaceStore; party: ERPRecord; metal: Metal; imit: boolean; onclose: () => void } = $props();
 const unit = untrack(() => unitOf(settingsOf(store.company), metal)), owes = untrack(() => plays(party, 'customer')), owed = untrack(() => plays(party, 'vendor'));
 const rupees = (paise?: number) => paise ? paise / 100 : undefined, weight = (mg?: number) => mg ? toUnit(mg, unit) : undefined;
 let creditRs = $state(untrack(() => rupees(party.creditLimitPaise))); let debitRs = $state(untrack(() => rupees(party.debitLimitPaise)));
 let creditFine = $state(untrack(() => weight(party.creditFineMg?.[metal]))); let debitFine = $state(untrack(() => weight(party.debitFineMg?.[metal])));
 let busy = $state(false); let error = $state('');
 let paise = $derived(amountOf(party, metal)); let fineMg = $derived(imit ? 0 : fineOf(party, metal));
 // Only what the dialog shows is sent as changed: the side the party's type leaves out keeps what is saved there.
 async function save(e: SubmitEvent) {
  e.preventDefault(); busy = true; error = '';
  const toPaise = (v?: number) => Math.round((v || 0) * 100);
  try {
   await store.update({ ...party,
    ...(owes ? { creditLimitPaise: toPaise(creditRs) } : {}), ...(owed ? { debitLimitPaise: toPaise(debitRs) } : {}),
    ...(owes && !imit ? { creditFineMg: { ...party.creditFineMg, [metal]: fromUnit(creditFine, unit) } } : {}), ...(owed && !imit ? { debitFineMg: { ...party.debitFineMg, [metal]: fromUnit(debitFine, unit) } } : {}) });
   toast.success('Limits saved'); onclose();
  } catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
</script>
{#snippet side(title: string, now: string)}<div class="flex flex-wrap items-baseline justify-between gap-x-3"><h4 class="font-medium">{title}</h4><span class="label tabular-nums">{now}</span></div>{/snippet}
<Dialog.Root bind:open={() => true, v => { if (!v) onclose(); }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>{limitsTitle(party)}</Dialog.Title><Dialog.Description>Leave a box empty for no limit. Bills and payments show the room left and warn when it runs out; they can still be saved.</Dialog.Description></Dialog.Header>
 <form class="grid gap-5" onsubmit={save}>
  {#if owes}<div class="grid gap-3">
   {@render side('They may owe you', paise > 0 || fineMg > 0 ? `Now ${[paise > 0 && money(paise), fineMg > 0 && `${grams(fineMg)} fine`].filter(Boolean).join(' · ')}` : 'Nothing now')}
   <div class={['grid gap-3', !imit && 'sm:grid-cols-2']}>
    <label class="field"><span class="label">Money (₹)</span><Input type="number" inputmode="decimal" min="0" step="0.01" bind:value={creditRs} placeholder="No limit"/></label>
    {#if !imit}<label class="field"><span class="label">Fine {metal.toLowerCase()} ({unit})</span><Input type="number" inputmode="decimal" min="0" step={unitStep(unit)} bind:value={creditFine} placeholder="No limit"/></label>{/if}
   </div></div>{/if}
  {#if owed}<div class="grid gap-3">
   {@render side('You may owe them', paise < 0 || fineMg < 0 ? `Now ${[paise < 0 && money(-paise), fineMg < 0 && `${grams(-fineMg)} fine`].filter(Boolean).join(' · ')}` : 'Nothing now')}
   <div class={['grid gap-3', !imit && 'sm:grid-cols-2']}>
    <label class="field"><span class="label">Money (₹)</span><Input type="number" inputmode="decimal" min="0" step="0.01" bind:value={debitRs} placeholder="No limit"/></label>
    {#if !imit}<label class="field"><span class="label">Fine {metal.toLowerCase()} ({unit})</span><Input type="number" inputmode="decimal" min="0" step={unitStep(unit)} bind:value={debitFine} placeholder="No limit"/></label>{/if}
   </div></div>{/if}
  <p class="label">The money limit is the same in every metal.{imit ? '' : ` The fine limit is ${metal.toLowerCase()}'s own.`}</p>
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer><Button type="button" variant="outline" onclick={onclose} disabled={busy}>Cancel</Button><Button type="submit" disabled={busy}>Save limits</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
