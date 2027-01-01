<script lang="ts">
 import { rateUnits } from '$lib/rateunit.svelte';
 import * as Table from '$lib/components/ui/table';
 import { instantOff, instantPrint } from '$lib/printroute';
 import { onMount } from 'svelte';
 import * as Tabs from '$lib/components/ui/tabs';
 import { ArrowLeft, BadgeCheck, Check, Eye, FileDown, FileInput, Printer, Search, X, Zap } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import Status from './Status.svelte';
 import LineTable from './LineTable.svelte';
 import AesConvert from './AesConvert.svelte';
 import AesAccept from './AesAccept.svelte';
 import TableMenu from './TableMenu.svelte';
 import { recordMenu } from '$lib/rowmenu';
 import { route, go, pageMemory } from '$lib/router.svelte';
 import { payState, settledOf } from '$lib/algorithms';
 import { dateLabel, docFine, fineLabel, gstRows, grams, hasRates, invoiceTypes, kindPath, lineStyle, money, paymentParts, processStatuses, rateText, shownUnit, taxLabel, type AesInvoice, type AesJob, type AesMatch, type ERPRecord } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { withPDF } from '$lib/waiting.svelte';
 // The Annex Ecosystem: invoices other businesses on AnnexOne billed to this one, one of them when id is set, those this one sent,
 // and businesses holding a customer's GSTIN, which get nothing until the seller confirms them. Processes: the product processes other
 // businesses make for this one, as their customer, which are finished and what each costs. The open tab is in the address, as in Settings.
 let {store,id,writable}:{store:WorkspaceStore;id?:string;writable:boolean}=$props();
 const tabs=['received','sent','processes','matches'];
 let tab=$derived(tabs.includes(route.query.get('tab')??'')?route.query.get('tab')!:'received');
 const memory=pageMemory<{query:string}>('aes');
 let query=$state(memory.was?.query??'');let loading=$state(!memory.was);let error=$state('');let pdfBusy=$state(false);let deciding=$state('');
 onMount(()=>{store.loadAes().catch(e=>error=(e as Error).message).finally(()=>loading=false)});
 $effect(()=>memory.keep({query}));
 let text=$derived(query.trim().toLowerCase());
 const matches=(...values:string[])=>values.join(' ').toLowerCase().includes(text);
 let received=$derived(store.aes.filter(r=>matches(r.code,r.from.name,r.from.gstin||'')));
 let sent=$derived(store.records.filter(r=>(r.kind==='invoices'||r.kind==='payments'||r.kind==='orders')&&r.aesTo&&matches(r.code,r.customerName,r.aesName||'')).sort((a,b)=>b.date.localeCompare(a.date)));
 // Those still waiting for an answer come first.
 let gstinRows=$derived(store.aesMatches.filter(m=>matches(m.customer.name,m.customer.gstin,m.company.name)).sort((a,b)=>Number(b.state==='ask')-Number(a.state==='ask')));
 let waiting=$derived(store.aesMatches.filter(m=>m.state==='ask').length);
 // Processes as jobs: one product a business makes for this one, its steps in order, what the finished ones cost and what is still to come.
 type Job={key:string;from:AesJob['from'];product:AesJob['product'];steps:AesJob[];done:number;donePaise:number;totalPaise:number;latest:string};
 let jobs=$derived.by(()=>{const by=new Map<string,Job>();
  for(const s of store.aesJobs.filter(s=>matches(s.name,s.code,s.product.name,s.product.code,s.from.name))){const key=`${s.from.id}|${s.product.id}`;let j=by.get(key);
   if(!j)by.set(key,j={key,from:s.from,product:s.product,steps:[],done:0,donePaise:0,totalPaise:0,latest:''});
   const cost=s.amountPaise??s.ratePaise??0;j.steps.push(s);j.totalPaise+=cost;if(s.status==='done'){j.done++;j.donePaise+=cost}if((s.createdAt??'')>j.latest)j.latest=s.createdAt??''}
  // The maker's own order; the steps of one product stand in it together, whenever each was added.
  for(const j of by.values())j.steps.sort((a,b)=>(a.place??0)-(b.place??0)||(a.createdAt??'').localeCompare(b.createdAt??'')||a.code.localeCompare(b.code,undefined,{numeric:true}));
  return [...by.values()].sort((a,b)=>Number(a.done===a.steps.length)-Number(b.done===b.steps.length)||b.latest.localeCompare(a.latest))});
 let finishedPaise=$derived(jobs.reduce((s,j)=>s+j.donePaise,0));
 let openSteps=$derived(store.aesJobs.filter(s=>s.status!=='done').length);
 const answers:Record<AesMatch['state'],string>={ask:'Waiting for you',yes:'Invoices go to them',no:'Not sent'};
 async function decide(m:AesMatch,send:boolean){deciding=m.customer.id;try{toast.success((await store.decideAes(m,send)).message)}catch(e){toast.error((e as Error).message)}finally{deciding=''}}
 // Payments reach the other business too. The seller recorded the direction: money it received is a payment this business made.
 // A purchase order reaches its supplier: the buyer sent it (mine), the supplier received an order to fill.
 const kindLabel=(r:ERPRecord,mine:boolean)=>r.kind==='orders'?(mine?'Purchase order sent':'Purchase order to you'):r.kind==='payments'?(r.direction==='received')===mine?'Payment received':'Payment made':`${invoiceTypes[r.type]||'Sales'} · ${taxLabel(r)}`;
 const notAdded=(r:AesInvoice)=>!r.aesAdded;
 let toAdd=$derived(store.aes.filter(notAdded).length);
 let marking=$state('');
 async function mark(r:AesInvoice,added:boolean){marking=r.id;try{toast.success((await store.markAesAdded(r,added)).message)}catch(e){toast.error((e as Error).message)}finally{marking=''}}
 let bill=$derived(id?store.aes.find(r=>r.id===id):undefined);
 let fine=$derived(fineLabel(bill?.lines??[]));
 let subtotal=$derived(bill?.lines.reduce((s,l)=>s+l.amountPaise,0)??0);
 // Right-click a bill (long-press on a phone). One received is drawn as its seller printed it; Instant Print sends that PDF to
 // AnnexOne Desktop. One sent is your own record, with its own menu.
 async function receivedPDF(r:AesInvoice,how:'print'|'instant'|'pdf'){try{await withPDF(`${how}:${r.id}`,async pdf=>{if(how==='pdf')await pdf.exportRecordPDF(r,r.from,[r.party],store.metal);else if(how==='print')await pdf.printRecordPDF(r,r.from,[r.party],store.metal);else toast.success(await instantPrint(store.company,r,()=>pdf.buildRecordPDF(r,r.from,[r.party],store.metal),undefined,undefined,()=>import('$lib/layoutvars').then(m=>m.documentVars(r,store.company))))})}catch(e){toast.error((e as Error).message)}}
 // Convert: a received invoice becomes one of this company's own, step by step (AesConvert).
 let converting=$state<AesInvoice|null>(null);let convertOpen=$state(false);
 const convert=(r:AesInvoice)=>{converting=r;convertOpen=true};
 const receivedMenu=(r:AesInvoice)=>[{label:'View',icon:Eye,href:`/aes/${r.id}`},writable&&r.kind==='invoices'&&{label:'Convert into my books',icon:FileInput,run:()=>convert(r)},{label:'Print',icon:Printer,run:()=>receivedPDF(r,'print'),separator:true},{label:'Instant Print',icon:Zap,run:()=>receivedPDF(r,'instant'),disabled:instantOff()||false},{label:'Download PDF',icon:FileDown,run:()=>receivedPDF(r,'pdf')},writable&&{label:r.aesAdded?'Not in my books yet':'Added to my books',icon:r.aesAdded?X:Check,separator:true,disabled:marking===r.id,run:()=>mark(r,!r.aesAdded)}];
 const sentMenu=(r:ERPRecord)=>recordMenu(r,{company:store.company,papers:x=>store.papers(x),metal:store.metal,writable});
 const place=(r:AesInvoice)=>[r.from.city,r.from.state].filter(Boolean).join(', ');
 // Received and sent are listed business by business: each business with its bills, payments and what is still due, then its rows.
 type Group<T>={key:string;name:string;sub:string;rows:T[];billed:number;paid:number;due:number;fine:number;todo:number;latest:string};
 function grouped<T extends ERPRecord>(rows:T[],keyOf:(r:T)=>string,nameOf:(r:T)=>string,subOf:(r:T)=>string,dueOf:(r:T)=>number,todo:(r:T)=>boolean){const by=new Map<string,Group<T>>();
  for(const r of rows){const key=keyOf(r);let g=by.get(key);if(!g)by.set(key,g={key,name:nameOf(r),sub:subOf(r),rows:[],billed:0,paid:0,due:0,fine:0,todo:0,latest:''});g.rows.push(r);
   if(r.kind==='invoices'){g.billed+=r.amountPaise;g.due+=dueOf(r);g.fine+=docFine(r)}else if(r.kind==='payments')g.paid+=r.amountPaise;if(todo(r))g.todo++;if(r.date>g.latest)g.latest=r.date}
  for(const g of by.values())g.rows.sort((a,b)=>b.date.localeCompare(a.date));
  return [...by.values()].sort((a,b)=>b.todo-a.todo||b.latest.localeCompare(a.latest))}
 // A received invoice converted into these books: the invoice it became. Its paid state is then this company's own, settled by
 // its own payments (lib/algorithms.ts); one not converted (nor ticked) reads paid as the seller's payments settle it (the API's aesPaid).
 let converted=$derived(new Map(store.records.filter(x=>x.kind==='invoices'&&x.aesFrom&&!x.is_delete).map(x=>[x.aesFrom!,x])));
 const receivedDue=(r:AesInvoice)=>{const own=converted.get(r.id);return own?Math.max(0,own.amountPaise-(settledOf(own,store.records)?.paidPaise??own.paidPaise)):Math.max(0,r.amountPaise-r.paidPaise)};
 let receivedGroups=$derived(grouped(received,r=>r.from.id,r=>r.from.name,r=>r.from.gstin||place(r),receivedDue,notAdded));
 let sentGroups=$derived(grouped(sent,r=>r.aesTo||r.customerId,r=>r.aesName||r.customerName,r=>r.customerName,r=>{const st=settledOf(r,store.records);return st?st.duePaise:Math.max(0,r.amountPaise-r.paidPaise)},r=>!r.aesAdded&&!r.aesConverted));
 let receivedAt=$derived(new Map(received.map((r,i)=>[r.id,i])));let sentAt=$derived(new Map(sent.map((r,i)=>[r.id,i])));
 // A received bill prints as the seller's own, with the seller's print settings and this company as its customer.
 async function makePDF(use:'exportRecordPDF'|'printRecordPDF'){if(!bill)return;pdfBusy=true;error='';try{const b=bill;await withPDF(`${use}:${b.id}`,pdf=>pdf[use](b,b.from,[b.party],store.metal))}catch(e){error=(e as Error).message}finally{pdfBusy=false}}
</script>
<!-- One business's head: who it is, then its bills, payments, fine and what is still due, and what is not in the books yet. -->
{#snippet groupHead(g:{name:string;sub:string;rows:unknown[];billed:number;paid:number;due:number;fine:number;todo:number},how:string)}
 <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-t-lg border bg-muted/50 px-3 py-2.5">
  <div class="min-w-0"><div class="font-semibold">{g.name}</div><div class="label">{g.sub}{g.sub?' · ':''}{g.rows.length} entr{g.rows.length===1?'y':'ies'}</div></div>
  <dl class="flex flex-wrap gap-x-5 gap-y-1 text-sm tabular-nums"><div><dt class="label">Bills {how}</dt><dd class="font-medium">{money(g.billed)}</dd></div>{#if g.fine}<div><dt class="label">Fine</dt><dd class="font-medium">{grams(g.fine)}</dd></div>{/if}<div><dt class="label">Payments</dt><dd class="font-medium">{money(g.paid)}</dd></div><div><dt class="label">Still due</dt><dd class={['font-semibold',g.due>0&&'text-red-700']}>{money(g.due)}</dd></div>{#if g.todo}<div><dt class="label">Not in the books</dt><dd class="font-medium">{g.todo}</dd></div>{/if}</dl>
 </div>
{/snippet}
<!-- Whether AnnexOne has checked that a business's GSTIN is theirs, or they only typed it in. -->
{#snippet proof(ok?:boolean)}<span class={['flex items-center gap-1 text-xs',ok?'text-emerald-800':'text-amber-800']}>{#if ok}<BadgeCheck class="size-3.5 shrink-0"/>GSTIN verified{:else}GSTIN not verified{/if}</span>{/snippet}
{#snippet empty(words:string)}<p class="label px-2 py-8 text-center">{loading?'Loading…':text?'No matching invoices.':words}</p>{/snippet}
{#if id}
 <div class="mx-auto grid max-w-5xl gap-3">
  <Button variant="ghost" size="sm" class="no-print justify-self-start" href="/aes"><ArrowLeft data-icon="inline-start"/>AES invoices</Button>
  {#if bill}<section class="grid gap-5 rounded-lg border bg-white p-4 md:p-6">
   <div class="flex flex-wrap items-start justify-between gap-3">
    <div class="min-w-0"><div class="label flex items-center gap-1.5"><span class={['metal-dot',bill.metal.toLowerCase()]}></span>{bill.metal} · {bill.kind==='payments'||bill.kind==='orders'?kindLabel(bill,false):`${invoiceTypes[bill.type]||'Sales'} invoice · ${taxLabel(bill)}`}</div><h2 class="text-2xl font-semibold break-words">{bill.code}</h2><div class="label">{dateLabel(bill.date)}{bill.dueDate?` · due ${dateLabel(bill.dueDate)}`:''}</div></div>
    <div class="text-right"><Status value={converted.get(bill.id)&&bill.kind==='invoices'?payState(converted.get(bill.id)!,store.records):bill.status}/>{#if converted.get(bill.id)}<a class="label block hover:underline" href={`/invoices/${converted.get(bill.id)!.id}`}>Converted to {converted.get(bill.id)!.code}</a>{/if}</div>
   </div>
   <dl class="facts"><div><dt>From</dt><dd>{bill.from.name}</dd></div><div><dt>GSTIN</dt><dd>{bill.from.gstin||'—'}{#if bill.from.gstin}{@render proof(bill.from.gstinVerified)}{/if}</dd></div><div><dt>Phone</dt><dd>{bill.from.phone||'—'}</dd></div><div><dt>Address</dt><dd>{[bill.from.address,place(bill)].filter(Boolean).join(', ')||'—'}</dd></div></dl>
   {#if bill.kind==='payments'}<dl class="facts">{#each paymentParts(bill,rateUnits[shownUnit()]) as x}<div><dt>{x.label}</dt><dd>{x.value}</dd></div>{/each}<div><dt>Total</dt><dd>{money(bill.amountPaise)}</dd></div></dl>
   {:else}<div class="overflow-x-auto rounded-md border px-2"><LineTable lines={bill.lines} style={lineStyle(bill)}/></div>
   <dl class="ml-auto grid w-full max-w-xs gap-1 tabular-nums">
    {#if fine}<div class="flex justify-between"><dt>Fine</dt><dd>{fine}</dd></div>{/if}
    <div class="flex justify-between"><dt>Subtotal</dt><dd>{money(subtotal)}</dd></div>
    {#if bill.discountPaise}<div class="flex justify-between"><dt>Discount</dt><dd>−{money(bill.discountPaise)}</dd></div>{/if}
    {#if bill.noTax}<div class="flex justify-between"><dt>Tax</dt><dd>Without tax</dd></div>{:else}{#each gstRows(bill.lines,bill.igst) as x}<div class="flex justify-between"><dt>{x.label}</dt><dd>{money(x.paise)}</dd></div>{/each}{/if}
    <div class="flex justify-between border-t pt-1 font-semibold"><dt>Total</dt><dd>{money(bill.amountPaise)}</dd></div>
    <div class="flex justify-between"><dt>Paid</dt><dd>{money(bill.paidPaise)}</dd></div>
    <div class="flex justify-between font-semibold"><dt>Balance due</dt><dd>{money(bill.amountPaise-bill.paidPaise)}</dd></div>
   </dl>{/if}
   <AesAccept {store} id={bill.id} code={bill.code} accept={bill.aesAccept} rev={bill.rev} total={bill.amountPaise} buyer other={bill.from.name} {writable}/>
   {#if writable}<label class="no-print flex items-center gap-2 rounded-md border p-3 font-medium"><Checkbox checked={!!bill.aesAdded} disabled={marking===bill.id} onCheckedChange={v=>mark(bill!,v)}/>Added to my books{#if !bill.aesAdded}<span class="label font-normal">· a reminder comes two days after it arrived or changed</span>{/if}</label>{/if}
   {#if bill.notes}<div><div class="label">Notes</div><p class="whitespace-pre-wrap">{bill.notes}</p></div>{/if}
   {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
   <div class="no-print flex flex-wrap gap-2 border-t pt-4">{#if writable&&bill.kind==='invoices'}<Button onclick={()=>convert(bill!)}><FileInput data-icon="inline-start"/>{bill.aesAdded?'Convert again':'Convert into my books'}</Button>{/if}<Button variant="outline" disabled={pdfBusy} onclick={()=>makePDF('exportRecordPDF')}><FileDown data-icon="inline-start"/>{pdfBusy?'Preparing…':'PDF'}</Button><Button variant="outline" disabled={pdfBusy} onclick={()=>makePDF('printRecordPDF')}><Printer data-icon="inline-start"/>Print</Button></div>
  </section>
  {:else if error}<p class="text-destructive" role="alert">{error}</p>
  {:else}<p class="label py-8 text-center">{loading?'Loading…':'This invoice is not here any more. The business that sent it may have withdrawn it.'}</p>{/if}
 </div>
{:else}
 <div class="grid gap-3">
  <p class="label">Invoices businesses on AnnexOne made for you, those you sent, and the processes they make for you. Add a customer with Find, by username or GSTIN, and their invoices go to them; turn sending or receiving off in <a href="/settings?tab=aes" class="underline underline-offset-2">Settings</a>.</p>
  <div class="relative max-w-md"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search AES invoices" placeholder="Search business, GSTIN or invoice…" bind:value={query}/></div>
  {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
  <Tabs.Root value={tab} onValueChange={v=>go(`/aes?tab=${v}`,true)} class="grid gap-3">
   <Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="AES invoices">
    {#each [['received',`Received (${received.length}${toAdd?`, ${toAdd} not in your books`:''})`],['sent',`Sent (${sent.length})`],['processes',`Processes (${store.aesJobs.length}${openSteps?`, ${openSteps} not finished`:''})`],['matches',`GSTIN matches${waiting?` (${waiting} to check)`:''}`]] as [value,label] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{label}</Tabs.Trigger>{/each}
   </Tabs.List>
   <Tabs.Content value="received" class="grid gap-3"><TableMenu rows={received} menu={receivedMenu} class="grid gap-3">{#each receivedGroups as g (g.key)}{@render groupHead(g,'billed you')}<div class="overflow-x-auto rounded-b-lg border border-t-0 px-2"><Table.Root class="data-table w-full"><thead><tr><th>Invoice or payment</th><th>Date</th><th class="num">Fine</th><th class="num">Amount</th><th class="num">Balance due</th><th>Status</th><th>In your books</th></tr></thead><tbody>
    {#each g.rows as r (r.id)}{const own=$derived(converted.get(r.id))}<tr data-menu={receivedAt.get(r.id)}><td><a class="font-medium hover:underline" href={`/aes/${r.id}`}>{r.code}</a><div class="label flex items-center gap-1.5"><span class={['metal-dot',r.metal.toLowerCase()]}></span>{kindLabel(r,false)}{#if r.aesAccept}<span class={['rounded px-1.5 text-[11px] font-medium',r.aesAccept.undoBy?'bg-amber-500/15 text-amber-800':'bg-emerald-500/15 text-emerald-700']}>{r.aesAccept.undoBy?'Take back asked':'Accepted'}</span>{/if}</div></td><td class="whitespace-nowrap">{dateLabel(r.date)}</td><td class="num">{grams(r.kind==='payments'?r.fineMg+r.cutFineMg:docFine(r))}</td><td class="num">{money(r.amountPaise)}</td><td class="num">{r.kind==='payments'?'—':money(receivedDue(r))}</td><td>{#if r.kind==='payments'}<Status value={r.status}/>{:else}<Status value={own?payState(own,store.records):r.status}/>{#if !own}<div class="label" title="Worked out from the seller's payments and balance">by their books</div>{/if}{/if}</td>
     <td>{#if own}<a class="whitespace-nowrap hover:underline" href={`/invoices/${own.id}`}>Converted to {own.code}</a>{:else if writable}<div class="flex flex-wrap items-center gap-2"><label class="flex items-center gap-2 whitespace-nowrap"><Checkbox checked={!!r.aesAdded} disabled={marking===r.id} onCheckedChange={v=>mark(r,v)}/>{r.aesAdded?'Added':'Not yet'}</label>{#if r.kind==='invoices'&&!r.aesAdded}<Button size="sm" variant="outline" onclick={()=>convert(r)}><FileInput data-icon="inline-start"/>Convert</Button>{/if}</div>{:else}{r.aesAdded?'Added':'Not yet'}{/if}</td></tr>{/each}
   </tbody></Table.Root></div>{:else}<div class="rounded-lg border px-2">{@render empty('No business on AnnexOne has sent you an invoice yet.')}</div>{/each}</TableMenu></Tabs.Content>
   <Tabs.Content value="sent" class="grid gap-3"><TableMenu rows={sent} menu={sentMenu} class="grid gap-3">{#each sentGroups as g (g.key)}{@render groupHead(g,'you billed')}<div class="overflow-x-auto rounded-b-lg border border-t-0 px-2"><Table.Root class="data-table w-full"><thead><tr><th>Invoice or payment</th><th>Date</th><th class="num">Amount</th><th class="num">Balance due</th><th>Status</th><th>In their books</th></tr></thead><tbody>
    {#each g.rows as r (r.id)}{const st=$derived(settledOf(r,store.records))}<tr data-menu={sentAt.get(r.id)}><td><a class="font-medium hover:underline" href={`/${kindPath(r.kind)}/${r.id}`}>{r.code}</a><div class="label flex items-center gap-1.5"><span class={['metal-dot',r.metal.toLowerCase()]}></span>{kindLabel(r,true)}{#if r.aesAccept}<span class={['rounded px-1.5 text-[11px] font-medium',r.aesAccept.undoBy?'bg-amber-500/15 text-amber-800':'bg-emerald-500/15 text-emerald-700']}>{r.aesAccept.undoBy?'Take back asked':'Accepted'}</span>{/if}</div></td><td class="whitespace-nowrap">{dateLabel(r.date)}</td><td class="num">{money(r.amountPaise)}</td><td class="num">{r.kind==='invoices'?money(st?st.duePaise:Math.max(0,r.amountPaise-r.paidPaise)):'—'}</td><td><Status value={r.kind==='invoices'?payState(r,store.records):r.status}/></td><td>{#if r.aesConverted}<div class="whitespace-nowrap">Converted to {r.aesConverted}</div>{#if !r.aesAdded}<div class="label">You changed it since</div>{/if}{:else}{r.aesAdded?'Added':'Not yet'}{/if}</td></tr>{/each}
   </tbody></Table.Root></div>{:else}<div class="rounded-lg border px-2">{@render empty('Invoices you save for customers on AnnexOne show here.')}</div>{/each}</TableMenu></Tabs.Content>
   <Tabs.Content value="processes" class="grid gap-3">
    <p class="label">Processes businesses on AnnexOne make on products for you: each step, whether it is pending, in process or finished, and what it costs you. They show here once that business has you as its customer by your username, or by your GSTIN after it confirmed you. Finished costs come on that business's invoice.</p>
    {#if jobs.length}<p class="text-sm"><span class="font-medium">{money(finishedPaise)}</span> <span class="label">for finished processes</span></p>{/if}
    {#each jobs as j (j.key)}<section class="grid gap-2 rounded-lg border p-3">
     <div class="flex flex-wrap items-start justify-between gap-2"><div class="min-w-0"><div class="font-medium">{j.product.name} <span class="label font-normal">{j.product.code}</span></div><div class="label flex items-center gap-1.5">{#if j.product.metal}<span class={['metal-dot',j.product.metal.toLowerCase()]}></span>{j.product.metal} · {/if}by {j.from.name}{j.from.phone?` · ${j.from.phone}`:''}</div></div>
      <div class="text-right text-sm tabular-nums"><div><span class="font-medium">{j.done} of {j.steps.length}</span> finished</div><div class="label">{money(j.donePaise)} of {money(j.totalPaise)}</div></div></div>
     <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Process</th><th>Status</th><th>Finished</th><th class="num">Cost</th></tr></thead><tbody>
      {#each j.steps as s (s.id)}<tr><td><div class="font-medium">{s.name}</div><div class="label">{s.code}</div></td><td><span class={s.status==='done'?'font-medium':s.status==='in-process'?'':'text-muted-foreground'}>{processStatuses[s.status]}</span></td><td class="whitespace-nowrap">{s.completedAt?dateLabel(s.completedAt):'—'}</td><td class="num">{money(s.amountPaise??s.ratePaise??0)}{#if s.unit&&hasRates(s)}<span class="label block">{rateText({grams:s.unit!=='piece',pieces:s.unit!=='g'},s)}</span>{/if}</td></tr>{/each}
     </tbody></Table.Root></div>
    </section>{:else}<div class="rounded-lg border px-2">{@render empty('No business on AnnexOne makes processes for you yet.')}</div>{/each}
   </Tabs.Content>
   <Tabs.Content value="matches" class="grid gap-3">
    <p class="label">These businesses on AnnexOne hold the GSTIN of one of your customers. Verified: AnnexOne has checked that it is theirs. Not verified: they typed it in, and anyone could type another business's, so check the name, email and phone. Nothing goes to them until you say it is them.</p>
    <div class="overflow-x-auto rounded-lg border px-2">{#if gstinRows.length}<Table.Root class="data-table w-full"><thead><tr><th>Your customer</th><th>Business on AnnexOne</th><th class="num">Invoices</th><th>Answer</th>{#if writable}<th class="text-right">Is it them?</th>{/if}</tr></thead><tbody>
     {#each gstinRows as m (`${m.customer.id}/${m.company.id}`)}<tr><td><a class="font-medium hover:underline" href={`/customers/${m.customer.id}`}>{m.customer.name}</a><div class="label">{m.customer.gstin}</div></td><td><div class="font-medium">{m.company.name}</div>{@render proof(m.company.gstinVerified)}<div class="label">{[m.company.city,m.company.state].filter(Boolean).join(', ')}</div><div class="label">{[m.company.email,m.company.phone].filter(Boolean).join(' · ')}</div><div class="label">Joined {dateLabel(m.joined)}</div></td><td class="num">{m.invoices}</td><td class={m.state==='ask'?'font-medium':''}>{answers[m.state]}</td>
      {#if writable}<td><div class="flex justify-end gap-2">{#if m.state!=='yes'}<Button size="sm" disabled={!!deciding} onclick={()=>decide(m,true)}>Yes, send</Button>{/if}{#if m.state!=='no'}<Button size="sm" variant="outline" disabled={!!deciding} onclick={()=>decide(m,false)}>Not them</Button>{/if}</div></td>{/if}</tr>{/each}
    </tbody></Table.Root>{:else}{@render empty('No business on AnnexOne holds the GSTIN of a customer you have not added with Find.')}{/if}</div>
   </Tabs.Content>
  </Tabs.Root>
 </div>
{/if}
{#if converting}{#key converting.id}<AesConvert {store} bill={converting} bind:open={convertOpen}/>{/key}{/if}
