<script lang="ts">
 import { workShown } from '$lib/rateunit.svelte';
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Eye, FileDown, FolderOpen, Printer, Undo2, Zap } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import { dateLabel, fineOf, grams, invoiceTypes, money, owed, paymentParts, taxLabel, workDetail, type ERPRecord, type Settlement } from '$lib/types';
 import Owed from './Owed.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import TableMenu from './TableMenu.svelte';
 import { recordHref } from '$lib/rowmenu';
 import { askPrintOptions } from '$lib/printoptions.svelte';
 import { printDocument, instantPrint } from '$lib/printroute';
 import { withPDF } from '$lib/waiting.svelte';
 // Settled data: one party's settlements, or those of all customers or employees. What each closed shows only here,
 // as PDFs: the period's statement, and each document on its own.
 let {store,type,party,writable}:{store:WorkspaceStore;type:Settlement['type'];party?:ERPRecord;writable:boolean}=$props();
 let rows=$state<Settlement[]>([]);let loading=$state(true);let error=$state('');let busy=$state(false);
 let opened=$state<Awaited<ReturnType<WorkspaceStore['settled']>>|null>(null);let undoing=$state<Settlement|null>(null);
 let customers=$derived(type==='customers');
 async function load(){try{rows=await store.loadSettlements(type,party?.id)}catch(e){error=(e as Error).message}finally{loading=false}}
 onMount(load);
 // Runs one step at a time; its error shows above the list.
 async function step(call:()=>Promise<void>){busy=true;error='';try{await call()}catch(e){error=(e as Error).message}finally{busy=false}}
 const show=(s:Settlement)=>step(async()=>{opened=await store.settled(s.id)});
 const statement=(s:Settlement)=>step(async()=>{await withPDF(`settled:${s.id}`,async pdf=>{const {party:who,docs}=await store.settled(s.id);await pdf.exportSettlementPDF(s,who,docs,store.company,store.metal)})});
 const docPDF=(x:ERPRecord)=>step(async()=>{await withPDF(`pdf:${x.id}`,pdf=>pdf.exportRecordPDF(x,store.company,[opened!.party,...opened!.docs],store.metal))});
 // Right-click a settlement (long-press on a phone): Open, Print, Instant Print, PDF, Undo. Print: this browser's dialog; Instant Print:
 // AnnexOne Desktop prints the same statement at once. A closed document's row prints that document.
 const settledPDF=async(s:Settlement)=>{const [{buildSettlementPDF},{party:who,docs}]=await Promise.all([import('$lib/pdf'),store.settled(s.id)]);return {who,build:()=>buildSettlementPDF(s,who,docs,store.company,store.metal)}};
 // Instant Print asks the page in the Instant Print window first (Enter keeps what printed last); closing it prints nothing.
 const printSettled=async(s:Settlement,instant=false)=>{
  const options=instant?await askPrintOptions(store.company,`Settled statement · ${s.code}`,customers?'statement':'employee'):undefined;
  if(options===null)return;
  await step(async()=>{if(options){const [{instantSettlement},{party:who,docs}]=await Promise.all([import('$lib/pdf'),store.settled(s.id)]);toast.success(await instantSettlement(s,who,docs,store.company,store.metal,options))}else{const {build}=await settledPDF(s);await printDocument(build)}});
 };
 const settleMenu=(s:Settlement)=>[{label:'Open',icon:FolderOpen,run:()=>show(s)},{label:'View '+(customers?'customer':'employee'),icon:Eye,href:`/${type}/${s.customerId}`},{label:'Print',icon:Printer,run:()=>printSettled(s),separator:true},{label:'Instant Print',icon:Zap,run:()=>printSettled(s,true)},{label:'Statement PDF',icon:FileDown,run:()=>statement(s)},writable&&{label:'Undo settlement',icon:Undo2,danger:true,separator:true,run:()=>undoing=s}];
 const docBook=()=>[opened!.party,...opened!.docs];
 const printDoc=(x:ERPRecord,instant=false)=>step(async()=>{const {buildRecordPDF}=await import('$lib/pdf');const build=()=>buildRecordPDF(x,store.company,docBook(),store.metal);if(instant)toast.success(await instantPrint(store.company,x,build,undefined,undefined,()=>import('$lib/layoutvars').then(m=>m.recordVars(x,store.company,docBook(),store.metal))));else await printDocument(build)});
 const docMenu=(x:ERPRecord)=>[{label:'Print',icon:Printer,run:()=>printDoc(x)},{label:'Instant Print',icon:Zap,run:()=>printDoc(x,true)},{label:'Download PDF',icon:FileDown,run:()=>docPDF(x)}];
 const undo=()=>step(async()=>{toast.success((await store.undoSettlement(undoing!)).message);undoing=null;await load()});
 const detail=(x:ERPRecord)=>x.kind==='invoices'?`${invoiceTypes[x.type]||'Sales'} · ${taxLabel(x)}`:x.kind==='payments'?`${x.direction==='paid'?'Paid':'Received'} · ${paymentParts(x).map(p=>p.label).join(' + ')}`:x.kind==='works'?`${x.name} · ${workDetail(x,workShown)}`:`Paid · ${x.method}${x.fineMg?` · ${grams(x.fineMg)}`:''}`;
 const value=(x:ERPRecord)=>x.kind==='payments'?paymentParts(x).map(p=>p.short).join(' + '):money(x.amountPaise);
</script>
{#if error}<p class="text-destructive mb-2" role="alert">{error}</p>{/if}
<TableMenu {rows} menu={settleMenu} class="overflow-x-auto rounded-lg border px-2">
 {#if rows.length}<Table.Root class="data-table w-full"><thead><tr><th>Settlement</th>{#if !party}<th>{customers?'Customer':'Employee'}</th>{/if}<th class="num">Opening</th><th class="num">Carried forward</th><th class="num">Closed</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
  {#each rows as s,i (s.id)}<tr data-menu={i}>
   <td><div class="font-medium">{s.code}</div><div class="label">{dateLabel(s.date)}</div></td>
   {#if !party}<td><a class="hover:underline" href={`/${type}/${s.customerId}`}>{s.customerName}</a></td>{/if}
   <td class="num">{#if customers}<Owed value={fineOf(s,store.metal,true)} format={grams} suffix=" fine"/><div class="label mt-0.5">{owed(s.openingAmounts?.[store.metal]??0,money)}</div>{:else}<Owed value={s.openingPaise} format={money}/>{#if fineOf(s,store.metal,true)}<div class="label mt-0.5">{owed(fineOf(s,store.metal,true),grams)}</div>{/if}{/if}</td>
   <td class="num">{#if customers}<Owed value={fineOf(s,store.metal)} format={grams} suffix=" fine"/><div class="label mt-0.5">{owed(s.closingAmounts?.[store.metal]??0,money)}</div>{:else}<Owed value={s.closingPaise} format={money}/>{#if fineOf(s,store.metal)}<div class="label mt-0.5">{owed(fineOf(s,store.metal),grams)}</div>{/if}{/if}</td>
   <td class="num">{s.settledDocs}</td>
   <td class="no-print"><div class="flex justify-end gap-1"><Button variant="outline" size="sm" disabled={busy} onclick={()=>show(s)}><FolderOpen data-icon="inline-start"/>Open</Button><Button variant="outline" size="sm" disabled={busy} onclick={()=>statement(s)}><FileDown data-icon="inline-start"/>PDF</Button>{#if writable}<Button variant="ghost" size="icon-sm" aria-label={`Undo ${s.code}`} title="Undo this settlement" disabled={busy} onclick={()=>undoing=s}><Undo2/></Button>{/if}</div></td>
  </tr>{/each}
 </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">{loading?'Loading…':'Nothing settled yet. Settlement on a page of a customer or employee closes their account.'}</p>{/if}
</TableMenu>
<Dialog.Root open={!!opened} onOpenChange={o=>{if(!o)opened=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">
 {#if opened}<Dialog.Header><Dialog.Title>{opened.settlement.code} · {opened.party.name}</Dialog.Title><Dialog.Description>Settled on {dateLabel(opened.settlement.date)}. These are closed, and each opens as a PDF.</Dialog.Description></Dialog.Header>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <TableMenu rows={opened.docs} menu={docMenu} class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Reference</th><th>Date</th><th>Detail</th><th class="num">Amount</th><th class="text-right">PDF</th></tr></thead><tbody>
  {#each opened.docs as x,i (x.id)}<tr data-menu={i}><td class="font-medium whitespace-nowrap">{x.code}</td><td class="whitespace-nowrap">{dateLabel(x.date)}</td><td>{detail(x)}</td><td class="num">{value(x)}</td><td class="text-right"><Button variant="ghost" size="icon-sm" aria-label={`PDF of ${x.code}`} title="PDF" disabled={busy} onclick={()=>docPDF(x)}><FileDown/></Button></td></tr>{/each}
 </tbody></Table.Root></TableMenu>{/if}
</Dialog.Content></Dialog.Root>
<Dialog.Root open={!!undoing} onOpenChange={o=>{if(!o)undoing=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Undo {undoing?.code}?</Dialog.Title><Dialog.Description>Its {undoing?.settledDocs} documents come back to the lists and can be edited again, and the opening balance goes back to what it was. The closing balance stays the same. Only a party's latest settlement can be undone.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>undoing=null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={undo}>{busy?'Undoing…':'Undo settlement'}</Button></div></Dialog.Content></Dialog.Root>
