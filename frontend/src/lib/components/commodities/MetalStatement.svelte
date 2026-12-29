<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { Download, ReceiptText } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import DatePresets from '../general/DatePresets.svelte';
 import { buildMetalStatement } from '$lib/statement';
 import { dateLabel, forPDF, today, grams, type Company, type ERPRecord, type Metal } from '$lib/types';
 import { savePDF, withPDF } from '$lib/waiting.svelte';
 // The metal stock ledger of the metal the app works in: every entry with the running balance.
 let {company, records, metal}:{company:Company;records:ERPRecord[];metal:Metal}=$props();
 let from=$state('');let to=$state(today());let busy=$state(false);let exportError=$state('');
 let result=$derived.by(()=>{try{return {statement:buildMetalStatement(records,metal,{from,to}),error:''}}catch(e){return {statement:null,error:(e as Error).message}}});
 async function download(){busy=true;exportError='';try{await withPDF('metal-statement',async pdf=>{const r=await pdf.buildMetalStatementPDF(forPDF(company),records,metal,{from,to});savePDF(r.document, r.filename)})}catch(e){exportError=(e as Error).message}finally{busy=false}}
</script>
<div class="grid gap-4">
 <div class="flex flex-wrap items-end gap-3">
  <label class="grid gap-1.5"><span class="label">From (blank for all history)</span><Input type="date" bind:value={from} max={to||undefined}/></label>
  <label class="grid gap-1.5"><span class="label">To</span><Input type="date" bind:value={to} min={from||undefined}/></label>
  <Button variant="outline" class="ml-auto" onclick={download} disabled={busy||!result.statement}><Download data-icon="inline-start"/>{busy?'Preparing…':'Statement PDF'}</Button>
 </div>
 <DatePresets bind:from bind:to/>
 {#if result.error||exportError}<p class="text-destructive" role="alert">{result.error||exportError}</p>{/if}
 {#if result.statement}{const s=$derived(result.statement)}
  <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">{#each [['Opening',s.openingMg],['Added',s.inMg],['Removed',s.outMg],['Closing',s.closingMg]] as [label,mg]}<div class="rounded-2xl border p-3"><div class="label">{label}</div><div {@attach fit} class="text-lg font-semibold tabular-nums">{grams(Number(mg))}</div></div>{/each}</div>
  <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Date / entry</th><th>Source</th><th class="num">Added</th><th class="num">Removed</th><th class="num">Balance</th></tr></thead><tbody>
   {#each s.entries as e (e.id)}<tr><td><a class="font-medium hover:underline" href={`/metal-stock/${e.id}`}>{e.name}</a><div class="label">{dateLabel(e.date)} · {e.reference}</div></td><td>{e.source}</td><td class="num">{e.inMg?grams(e.inMg):'—'}</td><td class="num">{e.outMg?grams(e.outMg):'—'}</td><td class="num">{grams(e.balanceMg)}</td></tr>
   {:else}<tr><td colspan="5"><div class="grid justify-items-center gap-2 py-6 text-muted-foreground"><ReceiptText size={22}/><p>No metal stock entries in this period.</p></div></td></tr>{/each}
  </tbody></Table.Root></div>
  <p class="label">Fine payments received add to metal stock and fine paid out removes from it. Stock checks record what was weighed and move nothing. Deleted entries were reversed and are left out.</p>
 {/if}
</div>
