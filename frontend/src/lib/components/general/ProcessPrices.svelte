<script lang="ts" module>
 // What the price window answers: own false, every entry at the process's customer rate; own true, the work's own prices, in rupees to
 // the third decimal as typed (none: undefined): rowRates a piece for each piece row, in the work's order, gramRate a gram of net weight
 // (the weight on a difference work), and on a work with no piece rows pieces × pieceRate. null: the window was closed, the work is not
 // saved.
 export interface WorkPrices { gramRate?: number; pieces: number; pieceRate?: number }
 export interface PriceChoice extends WorkPrices { own: boolean; rowRates: (number | undefined)[] }
</script>
<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { Check, ListChecks, Workflow, Tags, CopyCheck, History } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as RadioGroup from '$lib/components/ui/radio-group';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import RateInput from './RateInput.svelte';
 import { priceOf } from '$lib/workform.svelte';
 import { money, moneyRate, grams, rateBasis, rateText, rateRupees, rateToMilli, hasRates, typedRates, flatRate, unitsPaise, profitTone, type Company, type ERPRecord, type Process, type WorkPiece } from '$lib/types';
 // Saving a work on a process step a customer pays for asks how that customer is charged for it: every entry at the process's customer
 // rate (the default, which follows the process when its rate changes), or each entry at a price of its own, when its pieces are not all
 // worth the same: ₹ a piece for each piece row and, for a product priced both ways, net weight × ₹ a gram on top. A work with no piece
 // rows may still be priced by pieces: the pieces are typed here. Each row starts at its own saved price, else the last price this
 // customer was given for a row of that name (last), else the process's rate. Mirrors the API's ownCharge.
 // carried: another work of the step carries its one price already.
 let { company, step, product, customerName, last, carried, diff = false, rows, mg, amountPaise, start, done }:
  { company: Company; step: Process; product: ERPRecord; customerName: string; last: Record<string, number>; carried: boolean; diff?: boolean;
    rows: WorkPiece[]; mg: number; amountPaise: number; start: WorkPrices & { own: boolean }; done: (choice: PriceChoice | null) => void } = $props();
 let basis = $derived(rateBasis(company, step)); let flat = $derived(flatRate(basis));
 // The last price of their own this customer was given for a row of that name, in rupees.
 const lastPrice = (name: string) => rateRupees(priceOf(last, name)) || undefined;
 let open = $state(true); let settled = false; let error = $state('');
 // The window opens afresh for each save, so it starts from the work and the step as they are then.
 const first = (() => {
  const b = rateBasis(company, step), own = start.own, usual = typedRates(step), each = b.pieces ? usual.piece : undefined;
  return {
   mode: (own ? 'entry' : 'rate') as 'rate' | 'entry',
   rowRates: rows.map(r => own ? rateRupees(r.customerRatePaise, r.customerRateMilli) || undefined : lastPrice(r.name) ?? each),
   gram: own ? start.gramRate : b.grams ? usual.price : undefined,
   pieces: own ? start.pieces || undefined : undefined,
   pieceRate: own ? start.pieceRate : each,
  };
 })();
 let mode = $state(first.mode);
 let rowRates = $state(first.rowRates);
 let gram = $state(first.gram);
 let pieces = $state<number | undefined>(first.pieces);
 let pieceRate = $state(first.pieceRate);
 let allRate = $state<number | undefined>();
 let totalPcs = $derived(rows.reduce((s, r) => s + r.pieces, 0));
 // The default: the process's rates × what the work did; a step on no template charges its price once, on its first work without prices
 // of its own, so nothing here when another work already carries it.
 let ratePaise = $derived(flat ? carried ? 0 : step.ratePaise ?? 0 : unitsPaise(basis, { mg, pcs: totalPcs }, step));
 const byPiece = (pcs: number, rate?: number) => Math.round(pcs * rateToMilli(rate) / 10);
 let rowPaise = $derived(rows.map((r, i) => byPiece(r.pieces, rowRates[i])));
 let typedPaise = $derived(rows.length ? 0 : byPiece(Math.round(pieces || 0), pieceRate));
 let weightPaise = $derived(Math.round(mg * rateToMilli(gram) / 10000));
 let ownPaise = $derived(rowPaise.reduce((s, v) => s + v, 0) + typedPaise + weightPaise);
 let customerPaise = $derived(mode === 'rate' ? ratePaise : ownPaise);
 let rateLine = $derived(flat ? `${money(step.ratePaise ?? 0)} for the whole step${carried ? ', already on another of its works' : ''}` : hasRates(step) ? `${rateText(basis, step)} for every entry` : 'No customer rate is set on this process');
 function close(choice: PriceChoice | null) { if (settled) return; settled = true; open = false; done(choice); }
 function applyAll() { if (allRate === undefined || allRate < 0) return; rowRates = rows.map(() => allRate); }
 function submit(e: SubmitEvent) {
  e.preventDefault(); error = '';
  if (mode === 'rate') { close({ own: false, rowRates: rows.map(() => undefined), pieces: 0 }); return; }
  const typed = [...rowRates, gram, pieceRate, pieces];
  if (typed.some(v => typeof v === 'number' && (!Number.isFinite(v) || v < 0)) || (pieces ?? 0) > 1000000) { error = 'Prices are zero or more, and pieces up to 1,000,000.'; return; }
  if (!Number.isSafeInteger(ownPaise) || ownPaise > 1e13) { error = 'The total is outside the supported range.'; return; }
  close({ own: true, rowRates: [...rowRates], gramRate: gram, pieces: rows.length ? 0 : Math.round(pieces || 0), pieceRate: rows.length ? undefined : pieceRate });
 }
</script>
<Dialog.Root bind:open onOpenChange={o => { if (!o) close(null); }}>
 <Dialog.Content class="sm:max-w-2xl">
  <Dialog.Header>
   <Dialog.Title>Price for {customerName || 'the customer'}</Dialog.Title>
   <Dialog.Description>{step.name} on {product.name} ({product.code}). How should {customerName || 'the customer'} pay for this work?</Dialog.Description>
  </Dialog.Header>
  <form class="grid gap-4" onsubmit={submit}>
   <RadioGroup.Root class="grid gap-2 sm:grid-cols-2" bind:value={mode} aria-label="Customer price">
    <label class={['flex cursor-pointer items-start gap-3 rounded-lg border p-3', mode === 'rate' && 'border-primary bg-primary/5 ring-1 ring-primary']}>
     <RadioGroup.Item class="mt-1" value="rate"/>
     <span class="grid gap-0.5"><span class="flex items-center gap-1.5 font-medium"><Workflow class="size-4 text-muted-foreground"/>Process rate</span><span class="label">{rateLine}</span><span class="font-semibold tabular-nums">{money(ratePaise)}</span></span>
    </label>
    <label class={['flex cursor-pointer items-start gap-3 rounded-lg border p-3', mode === 'entry' && 'border-primary bg-primary/5 ring-1 ring-primary']}>
     <RadioGroup.Item class="mt-1" value="entry"/>
     <span class="grid gap-0.5"><span class="flex items-center gap-1.5 font-medium"><ListChecks class="size-4 text-muted-foreground"/>Price each entry</span><span class="label">{rows.length ? 'Its own ₹ a piece for each row' : 'Pieces × ₹ a piece'}, plus {diff ? 'weight' : 'net weight'} × ₹ a gram</span><span class="font-semibold tabular-nums">{money(ownPaise)}</span></span>
    </label>
   </RadioGroup.Root>
   {#if mode === 'entry'}
    <div class="grid gap-3">
     {#if rows.length > 1}
      <div class="flex flex-wrap items-end gap-2">
       <label class="field"><span class="label">Same rate for every row (₹ a piece)</span><Input class="h-9 w-32 text-right" type="number" min="0" step="0.001" inputmode="decimal" bind:value={allRate} placeholder="0"/></label>
       <Button type="button" variant="outline" size="sm" class="h-9" disabled={allRate === undefined || allRate < 0} onclick={applyAll}><CopyCheck data-icon="inline-start"/>Apply to all {rows.length}</Button>
      </div>
     {/if}
     <div class="max-h-[45dvh] overflow-auto rounded-lg border">
      <Table.Root class="w-full text-sm">
       <thead class="sticky top-0 bg-muted text-left"><tr><th class="px-3 py-2 font-medium">Entry</th><th class="px-3 py-2 text-right font-medium">Pieces</th><th class="px-3 py-2 text-right font-medium max-sm:hidden">Employee</th><th class="px-3 py-2 text-right font-medium">Customer ₹/pc</th><th class="px-3 py-2 text-right font-medium">Amount</th></tr></thead>
       <tbody>
        {#each rows as r, i}{const was=$derived(lastPrice(r.name))}
         <tr class="border-t">
          <td class="px-3 py-1.5"><span class="font-medium">{r.name || `Row ${i + 1}`}</span>
           {#if was && rateToMilli(rowRates[i]) !== rateToMilli(was)}<button type="button" class="ml-1.5 inline-flex items-center gap-1 rounded-full border px-1.5 py-0.5 text-xs text-muted-foreground hover:bg-muted" title="The last price {customerName} was given for {r.name}" onclick={() => rowRates[i] = was}><History class="size-3"/>Last {moneyRate(0, rateToMilli(was))}</button>{/if}</td>
          <td class="px-3 py-1.5 text-right tabular-nums">{r.pieces || '—'}</td>
          <td class="px-3 py-1.5 text-right tabular-nums text-muted-foreground max-sm:hidden">{r.ratePaise || r.rateMilli ? moneyRate(r.ratePaise, r.rateMilli) : '—'}</td>
          <td class="px-3 py-1.5"><Input class="ml-auto h-8 w-24 text-right" type="number" min="0" step="0.001" inputmode="decimal" aria-label={`Customer rate a piece, ${r.name || `row ${i + 1}`}`} bind:value={rowRates[i]} placeholder="0"/></td>
          <td class="px-3 py-1.5 text-right font-medium tabular-nums">{money(rowPaise[i])}</td>
         </tr>
        {/each}
        {#if !rows.length}
         <tr class="border-t">
          <td class="px-3 py-1.5 font-medium">Pieces</td>
          <td class="px-3 py-1.5"><Input class="ml-auto h-8 w-20 text-right" type="number" min="0" max="1000000" step="1" inputmode="numeric" aria-label="Pieces for the customer" bind:value={pieces} placeholder="0"/></td>
          <td class="max-sm:hidden"></td>
          <td class="px-3 py-1.5"><Input class="ml-auto h-8 w-24 text-right" type="number" min="0" step="0.001" inputmode="decimal" aria-label="Customer rate a piece" bind:value={pieceRate} placeholder="0"/></td>
          <td class="px-3 py-1.5 text-right font-medium tabular-nums">{money(typedPaise)}</td>
         </tr>
        {/if}
        <tr class="border-t bg-muted/40">
         <td class="px-3 py-1.5"><span class="flex items-center gap-1.5 font-medium"><Tags class="size-3.5 text-muted-foreground"/>{diff ? 'Weight' : 'Net weight'}</span>{#if !mg}<span class="label block">None on this work yet: this part adds once it is filled in.</span>{/if}</td>
         <td class="px-3 py-1.5 text-right tabular-nums">{mg ? grams(mg) : '—'}</td>
         <td class="max-sm:hidden"></td>
         <td class="px-3 py-1.5"><div class="ml-auto w-32"><RateInput class="h-8 text-right" min="0" aria-label="Customer rate by weight" bind:value={gram} placeholder="0"/></div></td>
         <td class="px-3 py-1.5 text-right font-medium tabular-nums">{money(weightPaise)}</td>
        </tr>
       </tbody>
      </Table.Root>
     </div>
     <p class="label">Leave a rate blank for none. These prices stay with this work: a later change to the process's rate leaves them as they are.</p>
    </div>
   {/if}
   <p class="rounded-md bg-muted px-3 py-2 tabular-nums"><span class="font-medium">{customerName || 'The customer'} pays {money(customerPaise)}</span> · the work comes to {money(amountPaise)} · <span class={['font-semibold', profitTone(customerPaise - amountPaise)]}>profit {money(customerPaise - amountPaise)}</span></p>
   {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
   <Dialog.Footer><Button type="button" variant="ghost" onclick={() => close(null)}>Back to the work</Button><Button type="submit"><Check data-icon="inline-start"/>Save work</Button></Dialog.Footer>
  </form>
 </Dialog.Content>
</Dialog.Root>
