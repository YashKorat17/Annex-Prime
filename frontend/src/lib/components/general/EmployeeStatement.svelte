<script lang="ts">
 import { rateSaid, workShown } from '$lib/rateunit.svelte';
 import { onMount } from 'svelte';
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { Download, Printer, ReceiptText, Zap } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import DatePresets from './DatePresets.svelte';
 import * as Alert from '$lib/components/ui/alert';
 import { buildEmployeeStatement } from '$lib/statement';
 import { askPrintOptions } from '$lib/printoptions.svelte';
 import { instantOff } from '$lib/printroute';
 import { dateLabel, today, grams, signedGrams, money, owed, wageNote, workDetail, type Company, type ERPRecord } from '$lib/types';
 import { withPDF } from '$lib/waiting.svelte';
 // An employee's account for a period: the balances, their work added up template by template, and every work and work payment with
 // the running balance. A work's line gives its figures in one line, without its products (on the work's own page). Works credit the
 // employee (owed to them, payable) and payments debit them, as on the employee's page.
 let { employee, company, records, metal }: { employee: ERPRecord; company: Company; records: ERPRecord[]; metal?: string } = $props();
 let from = $state('');
 let to = $state(today());
 let busy = $state<'' | 'pdf' | 'print' | 'instant'>('');
 let exportError = $state('');
 let result = $derived.by(() => {
  try { return { statement: buildEmployeeStatement(employee, records, company, { from, to }, metal), error: '' }; }
  catch (error) { return { statement: null, error: (error as Error).message }; }
 });
 const count = (n: number) => n.toLocaleString('en-IN');
 const billed = (e: { netMg: number; weightMg: number }) => e.netMg || e.weightMg;
 // Print: this browser's print dialog. Instant Print: the Instant Print window asks the page (Enter keeps what printed last), then
 // AnnexOne Desktop prints the same PDF at once; closing the window prints nothing.
 async function make(how: 'pdf' | 'print' | 'instant') {
  if (!result.statement) return;
  const options = how === 'instant' ? await askPrintOptions(company, `Statement · ${employee.name}`, 'employee') : undefined;
  if (options === null) return;
  busy = how; exportError = '';
  try { await withPDF(`statement-${how}:${employee.id}`, async pdf => { if (how === 'pdf') await pdf.exportEmployeeStatementPDF(employee, company, records, { from, to }); else if (how === 'instant') toast.success(await pdf.instantEmployeeStatement(employee, company, records, { from, to }, options)); else await pdf.printEmployeeStatementPDF(employee, company, records, { from, to }); }); }
  catch (error) { exportError = (error as Error).message; }
  finally { busy = ''; }
 }
 onMount(() => {
  const onGlobalInstant = (e: Event) => {
   if (e.defaultPrevented || !result.statement) return;
   e.preventDefault();
   if (instantOff()) { toast.error(`Instant Print is off: ${instantOff()}`); return; }
   if (!busy) void make('instant');
  };
  const onGlobalPrint = (e: Event) => { if (e.defaultPrevented || !result.statement) return; e.preventDefault(); if (!busy) void make('print'); };
  window.addEventListener('annex:instant-print', onGlobalInstant);
  window.addEventListener('annex:print', onGlobalPrint);
  return () => { window.removeEventListener('annex:instant-print', onGlobalInstant); window.removeEventListener('annex:print', onGlobalPrint); };
 });
</script>

<section class="grid gap-5 pt-1" aria-label={`Statement for ${employee.name}`}>
 <div class="flex flex-wrap items-center justify-between gap-3">
  <div><h3 class="text-xl font-semibold">Employee statement</h3><p class="label">{employee.name} · {employee.code}</p></div>
  <div class="flex gap-2"><Button variant="outline" onclick={() => make('print')} disabled={!!busy || !result.statement}><Printer data-icon="inline-start"/>{busy === 'print' ? 'Preparing…' : 'Print'}</Button><Button variant="outline" onclick={() => make('instant')} disabled={!!busy || !result.statement || !!instantOff()} title={instantOff() || 'Print at once on the computer running AnnexOne Desktop'}><Zap data-icon="inline-start"/>{busy === 'instant' ? 'Sending…' : 'Instant Print'}</Button><Button variant="outline" onclick={() => make('pdf')} disabled={!!busy || !result.statement}><Download data-icon="inline-start"/>{busy === 'pdf' ? 'Preparing…' : 'Statement PDF'}</Button></div>
 </div>
 <div class="grid grid-cols-2 gap-4">
  <label class="grid gap-1.5"><span class="text-sm font-medium">From</span><Input type="date" bind:value={from} max={to || undefined}/><span class="label">Leave blank for everything since the last settlement.</span></label>
  <label class="grid gap-1.5"><span class="text-sm font-medium">To</span><Input type="date" bind:value={to} min={from || undefined}/></label>
 </div>
 <DatePresets bind:from bind:to/>
 {#if result.error || exportError}<Alert.Root variant="destructive"><Alert.Description>{result.error || exportError}</Alert.Description></Alert.Root>{/if}
 {#if result.statement}
  {const s = $derived(result.statement)}
  {const hasWeight = $derived(!!(s.openingFine || s.fineMg || s.paidFineMg || s.closingFine))}
  <div class="grid grid-cols-2 gap-4 rounded-lg border bg-muted p-4 sm:grid-cols-4">
   {#each [['Opening balance', owed(s.openingPaise, money), from ? `Before ${dateLabel(from)}` : 'At the last settlement'], ['Work done', money(s.workPaise), `${count(s.works)} work${s.works === 1 ? '' : 's'}${s.open ? `, ${s.open} unfinished` : ''}`], ['Paid', money(s.paidPaise), `${count(s.wages)} payment${s.wages === 1 ? '' : 's'}`], ['Closing balance', owed(s.closingPaise, money), s.closingPaise < 0 ? 'Owed to the employee' : s.closingPaise > 0 ? 'Advance with the employee' : 'Nothing due'], ...(hasWeight ? [['Opening weight', owed(s.openingFine, grams), from ? `Before ${dateLabel(from)}` : 'At the last settlement'], ['Difference weight', grams(s.fineMg), 'From difference + rate works'], ['Paid weight', grams(s.paidFineMg), 'Removed by payments'], ['Closing weight', owed(s.closingFine, grams), s.closingFine > 0 ? 'With the employee' : s.closingFine < 0 ? 'Returned extra' : 'Nil']] : [])] as [label, value, note] (label)}
    <div class="grid min-w-0 gap-1"><span class="label">{label}</span><strong {@attach fit} class="text-lg font-semibold tabular-nums break-words">{value}</strong><span class="label">{note}</span></div>
   {/each}
  </div>
  {#if s.templates.length}<section class="grid gap-2"><h4 class="font-medium">Work by template</h4>
   <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Template</th><th class="num">Works</th><th class="num">Weight</th><th class="num">Net</th><th class="num">Pieces</th><th class="num">Amount</th></tr></thead><tbody>
    {#each s.templates as t (t.key)}<tr><td class="font-medium">{t.name}</td><td class="num">{count(t.works)}{#if t.open}<div class="label">{t.open} unfinished</div>{/if}</td><td class="num">{grams(t.weightMg)}</td><td class="num">{t.netMg ? grams(t.netMg) : '—'}</td><td class="num">{t.pieces ? count(t.pieces) : '—'}</td><td class="num">{money(t.amountPaise)}</td></tr>{/each}
   </tbody><tfoot><tr class="font-semibold"><td>Total</td><td class="num">{count(s.works)}</td><td class="num">{grams(s.weightMg)}</td><td class="num">{s.netMg ? grams(s.netMg) : '—'}</td><td class="num">{s.pieces ? count(s.pieces) : '—'}</td><td class="num">{money(s.workPaise)}</td></tr></tfoot></Table.Root></div>
  </section>{/if}
  <section class="grid gap-2"><h4 class="font-medium">Account</h4>
   <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Date</th><th>Reference / particulars</th><th class="num">Weight</th><th class="num">Pieces</th><th class="num">Work</th><th class="num">Paid</th><th class="num">Balance</th></tr></thead><tbody>
    <tr class="font-medium"><td></td><td>Opening balance</td><td></td><td></td><td></td><td></td><td class="num whitespace-nowrap">{owed(s.openingPaise, money)}{#if hasWeight}<div class="label">{owed(s.openingFine, grams)}</div>{/if}</td></tr>
    {#each s.entries as e (e.id)}<tr>
     <td class="whitespace-nowrap">{dateLabel(e.date)}</td>
     <td class="min-w-56"><a class="font-medium hover:underline" href={`/${e.kind === 'work' ? 'works' : 'wages'}/${e.id}`}>{e.reference}</a> · {e.title}{e.name ? ` · ${e.name}` : ''}{#if e.open}<span class="ml-1.5 rounded-full border border-amber-500/50 bg-amber-500/15 px-2 py-0.5 text-xs font-medium text-amber-800">Unfinished</span>{/if}
      {#if e.kind === 'work' && workDetail(e.record)}<div class="label">{workDetail(e.record, workShown)}</div>{:else if e.kind === 'wage' && wageNote(e.record)}<div class="label">{wageNote(e.record, grams, money, rateSaid)}</div>{/if}</td>
     <td class="num">{e.kind === 'work' ? (billed(e) ? grams(billed(e)) : '—') : e.fineMg ? signedGrams(e.fineMg) : '—'}</td><td class="num">{e.pieces ? count(e.pieces) : '—'}</td>
     <td class="num">{e.kind === 'wage' ? '—' : e.open && !e.workPaise ? 'Unfinished' : money(e.workPaise)}</td><td class="num">{e.kind === 'wage' ? money(e.paidPaise) : '—'}</td><td class="num whitespace-nowrap">{owed(e.balancePaise, money)}{#if hasWeight}<div class="label">{owed(e.balanceFineMg, grams)}</div>{/if}</td>
    </tr>{:else}<tr><td colspan="7"><div class="grid justify-items-center gap-2 py-6 text-muted-foreground"><ReceiptText class="size-5"/><p>No works or work payments in this period.</p></div></td></tr>{/each}
   </tbody><tfoot><tr class="font-semibold"><td></td><td>Total</td><td class="num">{grams(s.entries.reduce((t, e) => t + (e.kind === 'work' ? billed(e) : 0), 0))}</td><td class="num">{s.pieces ? count(s.pieces) : '—'}</td><td class="num">{money(s.workPaise)}</td><td class="num">{money(s.paidPaise)}</td><td class="num whitespace-nowrap">{owed(s.closingPaise, money)}{#if hasWeight}<div class="label">{owed(s.closingFine, grams)}</div>{/if}</td></tr></tfoot></Table.Root></div>
  </section>
  <p class="label">Payable: owed to the employee; receivable: an advance they owe. Weight is the net weight a work is paid on, else the weight given. Unfinished works have no amount until their net weight or pieces are filled in. A work’s products are on its own page.</p>
 {/if}
</section>
