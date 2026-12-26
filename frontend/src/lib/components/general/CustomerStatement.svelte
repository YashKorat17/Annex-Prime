<script lang="ts">
  import { onMount } from 'svelte';
  import { Download, Printer, ReceiptText, Zap } from '@lucide/svelte';
  import { toast } from 'svelte-sonner';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import DatePresets from './DatePresets.svelte';
  import * as Field from '$lib/components/ui/field';
  import * as Table from '$lib/components/ui/table';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import * as Alert from '$lib/components/ui/alert';
  import { buildCustomerStatement, statementLines, statementParts, statementMoney, type CustomerStatement, type StatementLine } from '$lib/statement';
  import { askPrintOptions } from '$lib/printoptions.svelte';
  import { instantOff } from '$lib/printroute';
  import { dateLabel, today, grams, owed, isImitation, qtyLabel, settingsOf, unitOf, type Company, type ERPRecord, type Metal, owedTone } from '$lib/types';
  import { withPDF } from '$lib/waiting.svelte';

  // Amounts and fine are those of the metal the app works in; another metal's bills never show here. An imitation metal has no fine.
  let { customer, company, records, metal, demo = false }: { customer: ERPRecord; company: Company; records: ERPRecord[]; metal: Metal; demo?: boolean } = $props();
  let from = $state('');
  let to = $state(today());
  let busy = $state(false);
  let printing = $state(false);
  let exportError = $state('');
  // Detailed: every entry in date order with its products, tax and payment rows. Summary: one line a bill and a payment, in two
  // parts. What is on the page is what prints and downloads, and this device keeps the choice for the next customer.
  const detailKey = 'annexprime:statement-detail';
  let detail = $state((() => { try { return localStorage.getItem(detailKey) !== '0'; } catch { return true; } })());
  const setDetail = (v: string) => { if (!v) return; detail = v === 'detail'; try { localStorage.setItem(detailKey, detail ? '1' : '0'); } catch { /* no storage */ } };
  // A long account draws its first entries, then more on a press; the tiles above and the PDF always count all of them.
  const step = 100;
  let limit = $state(step);
  $effect(() => { void from; void to; limit = step; });
  let result = $derived.by(() => {
    try { return { statement: buildCustomerStatement(customer.id, records, { from, to }, metal), error: '' }; }
    catch (error) { return { statement: null, error: (error as Error).message }; }
  });
  let fineShown = $derived(!isImitation(settingsOf(company), metal));
  const fine = (mg: number) => owed(mg, grams);
  const signed = (v: number) => v ? `${v > 0 ? '+' : '−'}${grams(Math.abs(v))}` : '—';
  const signedMoney = (v: number) => v ? `${v > 0 ? '+' : '−'}${statementMoney(Math.abs(v))}` : '—';
  const quantity = (l: StatementLine) => l.weightMg || l.pieces ? qtyLabel(l.weightMg, l.pieces) : '';
  let unit = $derived(unitOf(settingsOf(company), metal));
  async function download() {
    if (!result.statement) return;
    busy = true; exportError = '';
    try {
      await withPDF(`statement:${customer.id}`, pdf => pdf.exportCustomerStatementPDF(customer, company, records, { from, to, detail }, metal, demo));
    } catch (error) { exportError = (error as Error).message; }
    finally { busy = false; }
  }
  // Print: this browser's print dialog. Instant Print: the Instant Print window asks the page (Enter keeps what printed last), then
  // AnnexOne Desktop prints the same PDF at once; closing the window prints nothing.
  async function printIt(instant = false) {
    if (!result.statement || demo) return;
    const options = instant ? await askPrintOptions(company, `Statement · ${customer.name}`) : undefined;
    if (options === null) return;
    printing = true; exportError = '';
    try {
      await withPDF(`print-statement:${customer.id}`, async pdf => {
        if (instant) toast.success(await pdf.instantCustomerStatement(customer, company, records, { from, to, detail }, metal, options));
        else await pdf.printCustomerStatement(customer, company, records, { from, to, detail }, metal);
      });
    } catch (error) { exportError = (error as Error).message; }
    finally { printing = false; }
  }
  onMount(() => {
    const onGlobalInstant = (e: Event) => {
      if (e.defaultPrevented || demo || !result.statement) return;
      e.preventDefault();
      if (instantOff()) { toast.error(`Instant Print is off: ${instantOff()}`); return; }
      if (!printing) void printIt(true);
    };
    const onGlobalPrint = (e: Event) => {
      if (e.defaultPrevented || demo || !result.statement) return;
      e.preventDefault();
      if (!printing) void printIt(false);
    };
    window.addEventListener('annex:instant-print', onGlobalInstant);
    window.addEventListener('annex:print', onGlobalPrint);
    return () => { window.removeEventListener('annex:instant-print', onGlobalInstant); window.removeEventListener('annex:print', onGlobalPrint); };
  });
</script>

<section class="customer-statement" aria-label={`Statement for ${customer.name}`}>
  <div class="statement-heading"><div><h3>Customer statement</h3><p>{customer.name} · {customer.code}</p></div><div class="flex gap-2">{#if !demo}<Button variant="outline" onclick={() => printIt()} disabled={printing || !result.statement}><Printer data-icon="inline-start"/>{printing ? 'Preparing…' : 'Print'}</Button><Button variant="outline" onclick={() => printIt(true)} disabled={printing || !result.statement || !!instantOff()} title={instantOff() || 'Print at once on the computer running AnnexOne Desktop'}><Zap data-icon="inline-start"/>Instant Print</Button>{/if}<Button variant="outline" onclick={download} disabled={busy || !result.statement}><Download data-icon="inline-start"/>{busy ? 'Preparing…' : 'Statement PDF'}</Button></div></div>
  <Field.FieldGroup class="statement-date-fields"><Field.Field><Field.FieldLabel for="statement-from">From</Field.FieldLabel><Input id="statement-from" type="date" bind:value={from} max={to || undefined}/><Field.FieldDescription>Leave blank for all history.</Field.FieldDescription></Field.Field><Field.Field><Field.FieldLabel for="statement-to">To</Field.FieldLabel><Input id="statement-to" type="date" bind:value={to} min={from || undefined}/></Field.Field></Field.FieldGroup>
  <DatePresets bind:from bind:to/>
  <ToggleGroup.Root type="single" variant="outline" size="sm" class="no-print" value={detail ? 'detail' : 'summary'} onValueChange={setDetail} aria-label="How much the statement shows"><ToggleGroup.Item value="detail">Detailed</ToggleGroup.Item><ToggleGroup.Item value="summary">Summary</ToggleGroup.Item></ToggleGroup.Root>
  {#if result.error || exportError}<Alert.Root variant="destructive"><Alert.Description>{result.error || exportError}</Alert.Description></Alert.Root>{/if}
  {#if result.statement}
    {const statement = $derived(result.statement)}
    <!-- Gold and silver are counted in fine, so it stands first; an imitation metal has the amounts alone. -->
    <div class="statement-summary">{#if fineShown}<div><span>Opening fine {metal.toLowerCase()}</span><strong class={owedTone(statement.openingFine)}>{fine(statement.openingFine)}</strong></div><div><span>Closing fine {metal.toLowerCase()}</span><strong class={owedTone(statement.closingFine)}>{fine(statement.closingFine)}</strong></div>{/if}<div><span>Opening balance</span><strong>{statementMoney(statement.openingPaise)}</strong></div><div><span>Closing balance</span><strong>{statementMoney(statement.closingPaise)}</strong></div><div><span>Invoices</span><strong>{statementMoney(statement.debitPaise)}</strong></div><div><span>Payments</span><strong>{statementMoney(statement.creditPaise)}</strong></div></div>
    {#if detail}{@render detailed(statement)}{:else}
    <!-- Two parts: invoices, then payments, each with its own totals. -->
    {const parts = $derived(statementParts(statement))}
    {#each [['Part 1 · Invoices', parts.invoices, 'No issued invoices in this period.'], ['Part 2 · Payments', parts.payments, 'No payments in this period.']] as const as [heading, part, empty]}
     <section class="grid gap-2"><h4 class="font-medium">{heading}</h4>
     <div class="statement-table"><Table.Root><Table.Header><Table.Row><Table.Head>Date / reference</Table.Head>{#if fineShown}<Table.Head>Fine {metal.toLowerCase()}</Table.Head>{/if}<Table.Head>Debit</Table.Head><Table.Head>Credit</Table.Head><Table.Head>Balance</Table.Head></Table.Row></Table.Header><Table.Body>
      {#each part.entries as entry}<Table.Row><Table.Cell><strong>{entry.reference}</strong><span class="statement-entry-date">{dateLabel(entry.date)}</span><span class="statement-entry-description">{entry.description}</span></Table.Cell>{#if fineShown}<Table.Cell>{signed(entry.fineMg)}</Table.Cell>{/if}<Table.Cell>{entry.debitPaise ? statementMoney(entry.debitPaise) : '—'}</Table.Cell><Table.Cell>{entry.creditPaise ? statementMoney(entry.creditPaise) : '—'}</Table.Cell><Table.Cell>{statementMoney(entry.balancePaise)}{#if fineShown}<span class="statement-entry-description"><span class={owedTone(entry.fineBalanceMg)}>{fine(entry.fineBalanceMg)}</span></span>{/if}</Table.Cell></Table.Row>
      {:else}<Table.Row><Table.Cell colspan={fineShown?5:4}><div class="statement-empty"><ReceiptText size={22}/><p>{empty}</p></div></Table.Cell></Table.Row>{/each}
      {#if part.entries.length}<Table.Row class="font-semibold"><Table.Cell>Total</Table.Cell>{#if fineShown}<Table.Cell>{signed(part.fineMg)}</Table.Cell>{/if}<Table.Cell>{statementMoney(part.debitPaise)}</Table.Cell><Table.Cell>{statementMoney(part.creditPaise)}</Table.Cell><Table.Cell></Table.Cell></Table.Row>{/if}
     </Table.Body></Table.Root></div></section>
    {/each}
    {/if}
    <p class="statement-caption">Issued invoices and completed payments only. The opening balance includes the customer's opening amount and any activity before the start date. Positive balances are payable by the customer. Balance is the running account balance after each entry, with the running {fineShown && detail ? 'fine above it' : 'fine below it'}.{#if detail} A plus adds to what the customer owes you, a minus takes off it.{/if}</p>
  {/if}
</section>

<!-- The balance after an entry: fine on top for gold and silver, the amount under it. -->
{#snippet balance(fineMg: number, paise: number)}{#if fineShown}<span class={['block font-medium', owedTone(fineMg)]}>{fine(fineMg)}</span>{/if}<span class={['block', !fineShown && 'font-medium', owedTone(paise)]}>{owed(paise, statementMoney)}</span>{/snippet}
<!-- Every entry with what is in it: a table where there is room for its columns, a card an entry on a phone. -->
{#snippet detailed(s: CustomerStatement)}
  {const shown = $derived(s.entries.slice(0, limit))}
  {const cols = $derived(fineShown ? 7 : 5)}
  <div class="@container grid gap-3">
   <div class="statement-table detail-table hidden @3xl:block"><Table.Root><Table.Header><Table.Row><Table.Head>Particulars</Table.Head><Table.Head>Net weight</Table.Head>{#if fineShown}<Table.Head>Touch + wastage</Table.Head><Table.Head>Fine {metal.toLowerCase()}</Table.Head>{/if}<Table.Head>Rate</Table.Head><Table.Head>Amount</Table.Head><Table.Head>Balance</Table.Head></Table.Row></Table.Header><Table.Body>
    <Table.Row class="bg-muted/50"><Table.Cell colspan={cols - 1}><strong>Opening balance</strong></Table.Cell><Table.Cell>{@render balance(s.openingFine, s.openingPaise)}</Table.Cell></Table.Row>
    {#each shown as entry (entry.id)}
     <Table.Row class="bg-muted/50" data-entry={entry.reference}><Table.Cell><strong translate="no">{entry.reference}</strong><span class="statement-entry-date">{dateLabel(entry.date)}</span><span class="statement-entry-description">{entry.description}</span></Table.Cell><Table.Cell></Table.Cell>{#if fineShown}<Table.Cell></Table.Cell><Table.Cell class="font-semibold">{signed(entry.fineMg)}</Table.Cell>{/if}<Table.Cell></Table.Cell><Table.Cell class="font-semibold">{signedMoney(entry.debitPaise - entry.creditPaise)}</Table.Cell><Table.Cell>{@render balance(entry.fineBalanceMg, entry.balancePaise)}</Table.Cell></Table.Row>
     {#each statementLines(entry, unit) as line}<Table.Row data-line><Table.Cell class="ps-6!">{line.name}{#if line.note}<span class="statement-entry-description">{line.note}</span>{/if}</Table.Cell><Table.Cell>{quantity(line)}</Table.Cell>{#if fineShown}<Table.Cell>{line.touch}</Table.Cell><Table.Cell>{line.fineMg ? signed(line.fineMg) : ''}</Table.Cell>{/if}<Table.Cell class="whitespace-normal!">{line.rate}</Table.Cell><Table.Cell>{line.paise ? signedMoney(line.paise) : ''}</Table.Cell><Table.Cell></Table.Cell></Table.Row>{/each}
    {:else}<Table.Row><Table.Cell colspan={cols}>{@render nothing()}</Table.Cell></Table.Row>{/each}
    {#if shown.length === s.entries.length}<Table.Row class="bg-muted/50 font-semibold"><Table.Cell>Closing balance</Table.Cell><Table.Cell></Table.Cell>{#if fineShown}<Table.Cell></Table.Cell><Table.Cell>{signed(s.closingFine - s.openingFine)}</Table.Cell>{/if}<Table.Cell></Table.Cell><Table.Cell>{signedMoney(s.closingPaise - s.openingPaise)}</Table.Cell><Table.Cell>{@render balance(s.closingFine, s.closingPaise)}</Table.Cell></Table.Row>{/if}
   </Table.Body></Table.Root></div>
   <div class="grid gap-3 text-sm tabular-nums @3xl:hidden">
    {#each shown as entry (entry.id)}
     <article class="grid gap-2 rounded-lg border p-3" data-entry={entry.reference}>
      <div class="flex items-start justify-between gap-3"><div class="min-w-0"><strong translate="no">{entry.reference}</strong><span class="label block">{dateLabel(entry.date)}</span><span class="label block">{entry.description}</span></div>
       <div class="shrink-0 text-right font-semibold">{#if fineShown}<span class="block">{signed(entry.fineMg)}</span>{/if}<span class="block">{signedMoney(entry.debitPaise - entry.creditPaise)}</span></div></div>
      {#each statementLines(entry, unit) as line}<div class="flex items-start justify-between gap-3 border-t pt-2" data-line><div class="min-w-0"><span class="block break-words">{line.name}</span><span class="label block">{#each [quantity(line), fineShown ? line.touch : '', line.rate].filter(Boolean) as bit, i}{i ? ' × ' : ''}{bit}{/each}</span>{#if line.note}<span class="label block">{line.note}</span>{/if}</div>
       <div class="shrink-0 text-right">{#if fineShown && line.fineMg}<span class="block">{signed(line.fineMg)}</span>{/if}{#if line.paise}<span class="block">{signedMoney(line.paise)}</span>{/if}</div></div>{/each}
      <div class="flex items-start justify-between gap-3 border-t pt-2"><span class="label">Balance</span><div class="text-right">{@render balance(entry.fineBalanceMg, entry.balancePaise)}</div></div>
     </article>
    {:else}<div class="rounded-lg border">{@render nothing()}</div>{/each}
   </div>
   {#if s.entries.length > limit}<Button variant="outline" class="justify-self-center" onclick={() => limit += step}>Show more</Button>{/if}
  </div>
{/snippet}
{#snippet nothing()}<div class="statement-empty"><ReceiptText size={22}/><p>No invoices or payments in this period.</p></div>{/snippet}

<style>
 .customer-statement{display:flex;flex-direction:column;gap:22px;padding-top:6px;color:var(--foreground)}
 .statement-heading{display:flex;justify-content:space-between;align-items:center;gap:16px}
 .statement-heading h3{font-family:var(--font-sans);font-size:20px;font-weight:550;letter-spacing:-.5px}
 .statement-heading p{font-size:13px;color:var(--muted-foreground);margin-top:6px}
 .customer-statement :global(.statement-date-fields){display:grid;grid-template-columns:1fr 1fr;gap:18px}
 .statement-summary{display:grid;grid-template-columns:1fr 1fr;gap:18px;padding:19px;background:var(--muted);border:1px solid var(--border);border-radius:8px}
 .statement-summary>div{display:flex;flex-direction:column;gap:7px;min-width:0}
 .statement-summary span{font-size:12px;color:var(--muted-foreground)}
 .statement-summary strong{font-size:20px;font-weight:550;letter-spacing:-.4px;overflow-wrap:anywhere;font-variant-numeric:tabular-nums}
 .statement-table{border:1px solid var(--border);border-radius:7px;overflow:hidden}
 .statement-table :global([data-slot=table-head]){font-size:11px;color:var(--muted-foreground);padding:12px}
 .statement-table :global([data-slot=table-cell]){font-size:12px;padding:13px 12px;vertical-align:top;font-variant-numeric:tabular-nums;white-space:nowrap;color:var(--foreground)}
 .statement-table :global([data-slot=table-cell]:first-child){white-space:normal;min-width:160px}
 .statement-table :global([data-slot=table-cell]:not(:first-child)),.statement-table :global([data-slot=table-head]:not(:first-child)){text-align:right}
 .detail-table :global([data-slot=table-cell]),.detail-table :global([data-slot=table-head]){padding:8px}
 .detail-table :global([data-line] [data-slot=table-cell]){color:var(--muted-foreground);padding-block:5px;border:0}
 .statement-entry-date,.statement-entry-description{display:block;font-size:11px;color:var(--muted-foreground);margin-top:4px}
 .statement-entry-description{font-size:10px;line-height:1.5}
 .statement-caption{font-size:12px;color:var(--muted-foreground);line-height:1.7}
 .statement-empty{display:flex;flex-direction:column;align-items:center;gap:12px;padding:26px;color:var(--muted-foreground)}
 @media(max-width:580px){.statement-heading{flex-wrap:wrap}.statement-summary strong{font-size:18px}.statement-heading h3{font-size:19px}.statement-table :global([data-slot=table-cell]){font-size:11px}}
</style>
