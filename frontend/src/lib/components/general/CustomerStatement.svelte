<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { Download, Printer, ReceiptText, Zap } from '@lucide/svelte';
  import { toast } from 'svelte-sonner';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import DatePresets from './DatePresets.svelte';
  import * as Table from '$lib/components/ui/table';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import * as Alert from '$lib/components/ui/alert';
  import { fit } from '$lib/fit';
  import { rateUnits } from '$lib/rateunit.svelte';
  import { buildCustomerStatement, statementLines, statementParts, statementMoney, type CustomerStatement, type StatementEntry, type StatementLine, type StatementPart } from '$lib/statement';
  import { askPrintOptions } from '$lib/printoptions.svelte';
  import { instantOff } from '$lib/printroute';
  import { dateLabel, today, grams, owed, isImitation, qtyLabel, settingsOf, unitOf, type Company, type ERPRecord, type Metal, owedTone } from '$lib/types';
  import { withPDF } from '$lib/waiting.svelte';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import type { WorkspaceStore } from '$lib/workspace.svelte';
  import { pageMemory } from '$lib/router.svelte';

  // Amounts and fine are those of the metal the app works in; another metal's bills never show here. An imitation metal has no fine.
  // records: the demo's own; the app gives its store, and the bills and payments behind the statement are asked for when it opens (a
  // customer's page holds only their latest), then again after a change while it is open.
  let { customer, company, records: given, store, metal, demo = false }: { customer: ERPRecord; company: Company; records?: ERPRecord[]; store?: WorkspaceStore; metal: Metal; demo?: boolean } = $props();
  // Come back to from one of its bills, the statement stands as it was left, and is asked for again meanwhile.
  const memory = pageMemory<{ loaded: ERPRecord[] | null; from: string; to: string; limit: number }>('statement'), was = memory.was;
  let loaded = $state.raw<ERPRecord[] | null>(was?.loaded ?? null);
  let loadError = $state('');
  $effect(() => {
    if (!store) return;
    const from = store, id = customer.id, m = metal; void from.refreshed;
    let gone = false;
    untrack(() => from.statementOf(id, m)).then(s => { if (!gone) { loaded = [...s.rows, s.record]; loadError = ''; } }).catch(e => { if (!gone) loadError = (e as Error).message; });
    return () => { gone = true; };
  });
  let records = $derived(given ?? loaded);
  let from = $state(was?.from ?? '');
  let to = $state(was?.to ?? today());
  let busy = $state(false);
  let printing = $state(false);
  let exportError = $state('');
  // Both come in two parts, invoices then payments, each with its own totals. Detailed: every entry with its products, tax and payment
  // rows (v2.20: in parts too, before that all in date order). Summary: one line a bill and a payment. What is on the page is what
  // prints and downloads, and this device keeps the choice for the next customer.
  const detailKey = 'annexprime:statement-detail';
  let detail = $state((() => { try { return localStorage.getItem(detailKey) !== '0'; } catch { return true; } })());
  const setDetail = (v: string) => { if (!v) return; detail = v === 'detail'; try { localStorage.setItem(detailKey, detail ? '1' : '0'); } catch { /* no storage */ } };
  // A long account draws its first entries, then more on a press; the tiles above and the PDF always count all of them.
  const step = 100;
  let limit = $state(was?.limit ?? step);
  let dates = untrack(() => `${from}|${to}`);
  $effect(() => { const now = `${from}|${to}`; if (now !== dates) { dates = now; limit = step; } });
  $effect(() => memory.keep({ loaded, from, to, limit }));
  let result = $derived.by(() => {
    if (!records) return { statement: null, error: loadError };
    try { return { statement: buildCustomerStatement(customer.id, records, { from, to }, metal), error: '' }; }
    catch (error) { return { statement: null, error: (error as Error).message }; }
  });
  let fineShown = $derived(!isImitation(settingsOf(company), metal));
  // A balance: Dr is what the customer owes, Cr what is owed to them, as the PDF writes it.
  const side = (v: number, format: (n: number) => string) => v ? `${format(Math.abs(v))} ${v > 0 ? 'Dr' : 'Cr'}` : format(0);
  const signed = (v: number) => v ? `${v > 0 ? '+' : '−'}${grams(Math.abs(v))}` : '—';
  const signedMoney = (v: number) => v ? `${v > 0 ? '+' : '−'}${statementMoney(Math.abs(v))}` : '—';
  const quantity = (l: StatementLine) => l.weightMg || l.pieces ? qtyLabel(l.weightMg, l.pieces) : '';
  let unit = $derived(unitOf(settingsOf(company), metal));
  // What is in an entry. A single row of cash says nothing its entry does not, so the entry stands alone.
  const inside = (e: StatementEntry) => { const rows = statementLines(e, rateUnits[unit], rateUnits.g), [one] = rows; return rows.length === 1 && !one.weightMg && !one.pieces && !one.rate && !one.note ? [] : rows; };
  // From the opening balance to the closing one: what the bills and the payments moved, in the signs of the entries.
  const steps = (s: CustomerStatement) => { const { invoices: i, payments: p } = statementParts(s); return [
    { label: 'Opening balance', fine: owed(s.openingFine, grams), money: owed(s.openingPaise, statementMoney), tone: [owedTone(s.openingFine), owedTone(s.openingPaise)], end: false },
    { label: 'Invoices', fine: signed(i.fineMg), money: signedMoney(i.debitPaise - i.creditPaise), tone: ['', ''], end: false },
    { label: 'Payments', fine: signed(p.fineMg), money: signedMoney(p.debitPaise - p.creditPaise), tone: ['', ''], end: false },
    { label: 'Closing balance', fine: owed(s.closingFine, grams), money: owed(s.closingPaise, statementMoney), tone: [owedTone(s.closingFine), owedTone(s.closingPaise)], end: true },
  ]; };
  async function download() {
    if (!result.statement || !records) return;
    const rows = records;
    busy = true; exportError = '';
    try {
      await withPDF(`statement:${customer.id}`, pdf => pdf.exportCustomerStatementPDF(customer, company, rows, { from, to, detail }, metal, demo));
    } catch (error) { exportError = (error as Error).message; }
    finally { busy = false; }
  }
  // Print: this browser's print dialog. Instant Print: the Instant Print window asks the page (Enter keeps what printed last), then
  // AnnexOne Desktop prints the same PDF at once; closing the window prints nothing.
  async function printIt(instant = false) {
    if (!result.statement || !records || demo) return;
    const rows = records;
    const options = instant ? await askPrintOptions(company, `Statement · ${customer.name}`) : undefined;
    if (options === null) return;
    printing = true; exportError = '';
    try {
      await withPDF(`print-statement:${customer.id}`, async pdf => {
        if (instant) toast.success(await pdf.instantCustomerStatement(customer, company, rows, { from, to, detail }, metal, options));
        else await pdf.printCustomerStatement(customer, company, rows, { from, to, detail }, metal);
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

<section class="@container grid gap-5" aria-label={`Statement for ${customer.name}`}>
  <div class="flex flex-wrap items-center gap-x-4 gap-y-3">
    <div class="mr-auto min-w-0"><h3 class="truncate text-lg font-semibold tracking-tight" translate="no">{customer.name}</h3><p class="label text-sm" translate="no">{customer.code}</p></div>
    <div class="flex w-full gap-2 *:flex-1 @xl:w-auto @xl:*:flex-none">{#if !demo}<Button variant="outline" onclick={() => printIt()} disabled={printing || !result.statement}><Printer data-icon="inline-start"/>{printing ? 'Preparing…' : 'Print'}</Button><Button variant="outline" onclick={() => printIt(true)} disabled={printing || !result.statement || !!instantOff()} title={instantOff() || 'Print at once on the computer running AnnexOne Desktop'}><Zap data-icon="inline-start"/>Instant<span class="max-sm:hidden">Print</span></Button>{/if}<Button onclick={download} disabled={busy || !result.statement}><Download data-icon="inline-start"/>{busy ? 'Preparing…' : 'PDF'}</Button></div>
  </div>
  <div class="grid gap-3 rounded-xl border p-3 @xl:p-4">
    <div class="flex flex-wrap items-end gap-3">
      <label class="grid min-w-32 flex-1 gap-1.5 @xl:max-w-44"><span class="label">From</span><Input type="date" bind:value={from} max={to || undefined} title="Leave blank for all history"/></label>
      <label class="grid min-w-32 flex-1 gap-1.5 @xl:max-w-44"><span class="label">To</span><Input type="date" bind:value={to} min={from || undefined}/></label>
      <ToggleGroup.Root type="single" variant="outline" class="no-print w-full *:flex-1 @xl:ml-auto @xl:w-auto" value={detail ? 'detail' : 'summary'} onValueChange={setDetail} aria-label="How much the statement shows"><ToggleGroup.Item value="detail">Detailed</ToggleGroup.Item><ToggleGroup.Item value="summary">Summary</ToggleGroup.Item></ToggleGroup.Root>
    </div>
    <DatePresets bind:from bind:to/>
  </div>
  {#if result.error || exportError}<Alert.Root variant="destructive"><Alert.Description>{result.error || exportError}</Alert.Description></Alert.Root>{/if}
  {#if result.statement}
    {const statement = $derived(result.statement)}
    <!-- Gold and silver are counted in fine, so it stands first with the amount under it; an imitation metal has the amounts alone. -->
    <dl class="grid grid-cols-2 gap-px overflow-hidden rounded-xl border bg-border @2xl:grid-cols-4">{#each steps(statement) as x (x.label)}<div class={['grid min-w-0 content-start gap-1 p-3 @xl:p-4', x.end ? 'bg-muted' : 'bg-white']}><dt class="label text-sm">{x.label}</dt>{#if fineShown}<dd {@attach fit} class={['text-lg font-semibold tracking-tight tabular-nums', x.tone[0]]}>{x.fine}</dd>{/if}<dd {@attach fit} class={['tabular-nums', fineShown ? 'text-sm' : 'text-lg font-semibold tracking-tight', x.tone[1]]}>{x.money}</dd></div>{/each}</dl>
    <!-- Two parts: invoices, then payments, each with its own totals. -->
    {const parts = $derived(statementParts(statement))}
      {#each [['Invoices', parts.invoices, 'No issued invoices in this period.'], ['Payments', parts.payments, 'No payments in this period.']] as const as [heading, part, empty] (heading)}
        <section class="grid gap-2"><h4 class="font-semibold">{heading}</h4>
          {#if !part.entries.length}{@render nothing(empty)}{:else if detail}{@render detailed(part)}{:else}
            <div class="hidden overflow-hidden rounded-xl border @2xl:block"><Table.Root class="tabular-nums"><Table.Header><Table.Row class="hover:bg-transparent"><Table.Head class="ps-4">Date</Table.Head><Table.Head>Reference</Table.Head>{#if fineShown}<Table.Head class="text-right">Fine {metal.toLowerCase()}</Table.Head>{/if}<Table.Head class="text-right">Debit</Table.Head><Table.Head class="text-right">Credit</Table.Head><Table.Head class="pe-4 text-right">Balance</Table.Head></Table.Row></Table.Header><Table.Body>
              {#each part.entries.slice(0, limit) as entry (entry.id)}<Table.Row><Table.Cell class="ps-4 align-top">{dateLabel(entry.date)}</Table.Cell><Table.Cell class="align-top whitespace-normal"><span class="block font-medium" translate="no">{entry.reference}</span><span class="label block">{entry.description}</span></Table.Cell>{#if fineShown}<Table.Cell class="text-right align-top">{signed(entry.fineMg)}</Table.Cell>{/if}<Table.Cell class="text-right align-top">{entry.debitPaise ? statementMoney(entry.debitPaise) : '—'}</Table.Cell><Table.Cell class="text-right align-top">{entry.creditPaise ? statementMoney(entry.creditPaise) : '—'}</Table.Cell><Table.Cell class="pe-4 text-right align-top">{#if fineShown}<span class={['block', owedTone(entry.fineBalanceMg)]}>{side(entry.fineBalanceMg, grams)}</span>{/if}<span class={['block', owedTone(entry.balancePaise)]}>{side(entry.balancePaise, statementMoney)}</span></Table.Cell></Table.Row>{/each}
              <Table.Row class="bg-muted font-semibold hover:bg-muted"><Table.Cell class="ps-4" colspan={2}>Total</Table.Cell>{#if fineShown}<Table.Cell class="text-right">{signed(part.fineMg)}</Table.Cell>{/if}<Table.Cell class="text-right">{statementMoney(part.debitPaise)}</Table.Cell><Table.Cell class="text-right">{statementMoney(part.creditPaise)}</Table.Cell><Table.Cell></Table.Cell></Table.Row>
            </Table.Body></Table.Root></div>
            <div class="grid gap-3 @2xl:hidden">{#each part.entries.slice(0, limit) as entry (entry.id)}{@render card(entry, [])}{/each}</div>
            {@render more(part.entries.length)}{/if}</section>
      {/each}
    <p class="label text-sm text-pretty">Dr: the customer owes you. Cr: you owe the customer. A plus adds to what the customer owes, a minus takes off it. A balance is the whole account’s after that entry, invoices and payments together. Drafts and estimates are left out.</p>
  {:else if !result.error}<div class="grid gap-3" aria-label="Loading the statement" role="status"><Skeleton class="h-24 w-full rounded-xl"/><Skeleton class="h-64 w-full rounded-xl"/></div>{/if}
</section>

<!-- Every entry of a part with what is in it. A table where there is room: all the fine stands in one column and all the money in another,
     the entry's own first, then its rows, then the balance after it. A card an entry on a phone. -->
{#snippet detailed(part: StatementPart)}
  {const shown = $derived(part.entries.slice(0, limit))}
  <div class="grid gap-3">
    <div class="hidden overflow-hidden rounded-xl border @2xl:block"><Table.Root class="tabular-nums">
      <Table.Header><Table.Row class="hover:bg-transparent"><Table.Head class="w-full ps-4">Particulars</Table.Head><Table.Head class="text-right">Net weight</Table.Head>{#if fineShown}<Table.Head class="text-right">Purity</Table.Head><Table.Head class="text-right">Fine {metal.toLowerCase()}</Table.Head>{/if}<Table.Head class="text-right">Rate</Table.Head><Table.Head class="pe-4 text-right">Amount</Table.Head></Table.Row></Table.Header>
      {#each shown as entry (entry.id)}
        <Table.Body class="border-b last:border-b-0" data-entry={entry.reference}>
          <Table.Row class="border-0 bg-muted/60 font-semibold hover:bg-muted/60"><Table.Cell class="ps-4 whitespace-normal" colspan={fineShown ? 3 : 2}><span translate="no">{entry.reference}</span><span class="label ms-3 text-sm font-normal">{dateLabel(entry.date)}</span><span class="label ms-3 text-sm font-normal">{entry.description}</span></Table.Cell>{#if fineShown}<Table.Cell class="text-right">{signed(entry.fineMg)}</Table.Cell>{/if}<Table.Cell></Table.Cell><Table.Cell class="pe-4 text-right">{signedMoney(entry.debitPaise - entry.creditPaise)}</Table.Cell></Table.Row>
          {#each inside(entry) as line, i (i)}<Table.Row class="border-0 hover:bg-transparent" data-line><Table.Cell class="ps-4 whitespace-normal"><span class="block break-words">{line.name}</span>{#if line.note}<span class="label block">{line.note}</span>{/if}</Table.Cell><Table.Cell class="text-right align-top text-muted-foreground">{quantity(line)}</Table.Cell>{#if fineShown}<Table.Cell class="text-right align-top text-muted-foreground">{line.touch}</Table.Cell><Table.Cell class="text-right align-top">{line.fineMg ? signed(line.fineMg) : ''}</Table.Cell>{/if}<Table.Cell class="max-w-52 text-right align-top whitespace-normal text-muted-foreground">{line.rate.replaceAll(' / ', '\u00a0/\u00a0')}</Table.Cell><Table.Cell class="pe-4 text-right align-top">{line.paise ? signedMoney(line.paise) : ''}</Table.Cell></Table.Row>{/each}
          <Table.Row class="border-0 hover:bg-transparent"><Table.Cell class="label ps-4 text-sm" colspan={fineShown ? 3 : 2}>Balance</Table.Cell>{#if fineShown}<Table.Cell class={['text-right font-medium', owedTone(entry.fineBalanceMg)]}>{side(entry.fineBalanceMg, grams)}</Table.Cell>{/if}<Table.Cell></Table.Cell><Table.Cell class={['pe-4 text-right font-medium', owedTone(entry.balancePaise)]}>{side(entry.balancePaise, statementMoney)}</Table.Cell></Table.Row>
        </Table.Body>
      {/each}
      <Table.Body><Table.Row class="bg-muted font-semibold hover:bg-muted"><Table.Cell class="ps-4" colspan={fineShown ? 3 : 2}>Total</Table.Cell>{#if fineShown}<Table.Cell class="text-right">{signed(part.fineMg)}</Table.Cell>{/if}<Table.Cell></Table.Cell><Table.Cell class="pe-4 text-right">{signedMoney(part.debitPaise - part.creditPaise)}</Table.Cell></Table.Row></Table.Body>
    </Table.Root></div>
    <div class="grid gap-3 @2xl:hidden">{#each shown as entry (entry.id)}{@render card(entry, inside(entry))}{/each}
      <div class="flex items-start justify-between gap-3 rounded-xl bg-muted p-3 text-sm font-semibold tabular-nums"><span>Total</span><div class="text-right">{#if fineShown}<span class="block">{signed(part.fineMg)}</span>{/if}<span class="block">{signedMoney(part.debitPaise - part.creditPaise)}</span></div></div></div>
    {@render more(part.entries.length)}
  </div>
{/snippet}
{#snippet card(entry: StatementEntry, rows: StatementLine[])}
  <article class="overflow-hidden rounded-xl border text-sm tabular-nums" data-entry={entry.reference}>
    <div class="flex items-start justify-between gap-3 bg-muted/60 p-3"><div class="min-w-0"><span class="font-semibold" translate="no">{entry.reference}</span><span class="label ms-2">{dateLabel(entry.date)}</span><span class="label block">{entry.description}</span></div>
      <div class="shrink-0 text-right font-semibold">{#if fineShown && entry.fineMg}<span class="block">{signed(entry.fineMg)}</span>{/if}{#if entry.debitPaise !== entry.creditPaise || !fineShown || !entry.fineMg}<span class="block">{signedMoney(entry.debitPaise - entry.creditPaise)}</span>{/if}</div></div>
    {#each rows as line, i (i)}<div class="flex items-start justify-between gap-3 px-3 pt-2.5" data-line><div class="min-w-0"><span class="block break-words">{line.name}</span><span class="label block">{[quantity(line), fineShown ? line.touch : '', line.rate].filter(Boolean).join(' × ')}</span>{#if line.note}<span class="label block">{line.note}</span>{/if}</div>
      <div class="shrink-0 text-right">{#if fineShown && line.fineMg}<span class="block">{signed(line.fineMg)}</span>{/if}{#if line.paise}<span class="block">{signedMoney(line.paise)}</span>{/if}</div></div>{/each}
    <div class={['flex items-start justify-between gap-3 p-3', rows.length && 'mt-2.5 border-t']}><span class="label">Balance</span><div class="text-right font-medium">{#if fineShown}<span class={['block', owedTone(entry.fineBalanceMg)]}>{side(entry.fineBalanceMg, grams)}</span>{/if}<span class={['block', owedTone(entry.balancePaise)]}>{side(entry.balancePaise, statementMoney)}</span></div></div>
  </article>
{/snippet}
{#snippet more(total: number)}{#if total > limit}<Button variant="outline" class="justify-self-center" onclick={() => limit += step}>Show more ({total - limit})</Button>{/if}{/snippet}
{#snippet nothing(text: string)}<div class="label grid justify-items-center gap-3 rounded-xl border px-3 py-8 text-center text-sm"><ReceiptText class="size-5"/><p>{text}</p></div>{/snippet}
