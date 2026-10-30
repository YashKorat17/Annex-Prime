<script lang="ts">
  import { Download, ReceiptText } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import * as Field from '$lib/components/ui/field';
  import * as Table from '$lib/components/ui/table';
  import * as Alert from '$lib/components/ui/alert';
  import { buildCustomerStatement, statementParts, statementMoney } from '$lib/statement';
  import { dateLabel, today, grams, owed, type Company, type ERPRecord, type Metal } from '$lib/types';

  // Amounts cover every bill and payment; fine is shown for the metal the app works in.
  let { customer, company, records, metal, demo = false }: { customer: ERPRecord; company: Company; records: ERPRecord[]; metal: Metal; demo?: boolean } = $props();
  let from = $state('');
  let to = $state(today());
  let busy = $state(false);
  let exportError = $state('');
  let result = $derived.by(() => {
    try { return { statement: buildCustomerStatement(customer.id, records, { from, to }), error: '' }; }
    catch (error) { return { statement: null, error: (error as Error).message }; }
  });
  const pick = (gold: number, silver: number) => metal === 'Silver' ? silver : gold;
  const fine = (gold: number, silver: number) => owed(pick(gold, silver), grams);
  const signed = (gold: number, silver: number) => { const v = pick(gold, silver); return v ? `${v > 0 ? '+' : '−'}${grams(Math.abs(v))}` : '—'; };
  async function download() {
    if (!result.statement) return;
    busy = true; exportError = '';
    try {
      const { exportCustomerStatementPDF } = await import('$lib/pdf');
      await exportCustomerStatementPDF(customer, company, records, { from, to }, metal, demo);
    } catch (error) { exportError = (error as Error).message; }
    finally { busy = false; }
  }
</script>

<section class="customer-statement" aria-label={`Statement for ${customer.name}`}>
  <div class="statement-heading"><div><h3>Customer statement</h3><p>{customer.name} · {customer.code}</p></div><Button variant="outline" onclick={download} disabled={busy || !result.statement}><Download data-icon="inline-start"/>{busy ? 'Preparing…' : 'Statement PDF'}</Button></div>
  <Field.FieldGroup class="statement-date-fields"><Field.Field><Field.FieldLabel for="statement-from">From</Field.FieldLabel><Input id="statement-from" type="date" bind:value={from} max={to || undefined}/><Field.FieldDescription>Leave blank for all history.</Field.FieldDescription></Field.Field><Field.Field><Field.FieldLabel for="statement-to">To</Field.FieldLabel><Input id="statement-to" type="date" bind:value={to} min={from || undefined}/></Field.Field></Field.FieldGroup>
  {#if result.error || exportError}<Alert.Root variant="destructive"><Alert.Description>{result.error || exportError}</Alert.Description></Alert.Root>{/if}
  {#if result.statement}
    {@const statement = result.statement}
    <div class="statement-summary"><div><span>Opening balance</span><strong>{statementMoney(statement.openingPaise)}</strong></div><div><span>Invoices</span><strong>{statementMoney(statement.debitPaise)}</strong></div><div><span>Payments</span><strong>{statementMoney(statement.creditPaise)}</strong></div><div><span>Closing balance</span><strong>{statementMoney(statement.closingPaise)}</strong></div><div><span>Opening fine {metal.toLowerCase()}</span><strong>{fine(statement.openingFine.goldMg, statement.openingFine.silverMg)}</strong></div><div><span>Closing fine {metal.toLowerCase()}</span><strong>{fine(statement.closingFine.goldMg, statement.closingFine.silverMg)}</strong></div></div>
    <!-- Two parts: invoices, then payments, each with its own totals. -->
    {@const parts = statementParts(statement)}
    {#each [['Part 1 · Invoices', parts.invoices, 'No issued invoices in this period.'], ['Part 2 · Payments', parts.payments, 'No payments in this period.']] as const as [heading, part, empty]}
     <section class="grid gap-2"><h4 class="font-medium">{heading}</h4>
     <div class="statement-table"><Table.Root><Table.Header><Table.Row><Table.Head>Date / reference</Table.Head><Table.Head>Fine {metal.toLowerCase()}</Table.Head><Table.Head>Debit</Table.Head><Table.Head>Credit</Table.Head><Table.Head>Balance</Table.Head></Table.Row></Table.Header><Table.Body>
      {#each part.entries as entry}<Table.Row><Table.Cell><strong>{entry.reference}</strong><span class="statement-entry-date">{dateLabel(entry.date)}</span><span class="statement-entry-description">{entry.description}</span></Table.Cell><Table.Cell>{signed(entry.goldMg,entry.silverMg)}</Table.Cell><Table.Cell>{entry.debitPaise ? statementMoney(entry.debitPaise) : '—'}</Table.Cell><Table.Cell>{entry.creditPaise ? statementMoney(entry.creditPaise) : '—'}</Table.Cell><Table.Cell>{statementMoney(entry.balancePaise)}<span class="statement-entry-description">{fine(entry.goldBalanceMg, entry.silverBalanceMg)}</span></Table.Cell></Table.Row>
      {:else}<Table.Row><Table.Cell colspan={5}><div class="statement-empty"><ReceiptText size={22}/><p>{empty}</p></div></Table.Cell></Table.Row>{/each}
      {#if part.entries.length}<Table.Row class="font-semibold"><Table.Cell>Total</Table.Cell><Table.Cell>{signed(part.goldMg,part.silverMg)}</Table.Cell><Table.Cell>{statementMoney(part.debitPaise)}</Table.Cell><Table.Cell>{statementMoney(part.creditPaise)}</Table.Cell><Table.Cell></Table.Cell></Table.Row>{/if}
     </Table.Body></Table.Root></div></section>
    {/each}
    <p class="statement-caption">Issued invoices and completed payments only. The opening balance includes the customer's opening amount and any activity before the start date. Positive balances are payable by the customer. Balance is the running account balance after each entry, with the running fine below it.</p>
  {/if}
</section>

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
 .statement-entry-date,.statement-entry-description{display:block;font-size:11px;color:var(--muted-foreground);margin-top:4px}
 .statement-entry-description{font-size:10px;line-height:1.5}
 .statement-caption{font-size:12px;color:var(--muted-foreground);line-height:1.7}
 .statement-empty{display:flex;flex-direction:column;align-items:center;gap:12px;padding:26px;color:var(--muted-foreground)}
 @media(max-width:580px){.statement-heading{flex-wrap:wrap}.statement-summary strong{font-size:18px}.statement-heading h3{font-size:19px}.statement-table :global([data-slot=table-cell]){font-size:11px}}
</style>
