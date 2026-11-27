<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Tabs } from 'bits-ui';
 import { FileDown, LockKeyhole, LogOut } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { pub } from '$lib/api';
 import { dateLabel, docFine, fineLabel, grams, gstRows, invoiceTypes, lineStyle, money, normalize, paymentParts, statusLabels, taxLabel, whenLabel, type ERPRecord, type LinkAccount, type LinkPage, type Metal } from '$lib/types';
 import Status from '../Status.svelte';
 import LineTable from '../LineTable.svelte';
 import Frame from './Frame.svelte';
 import Closed from './Closed.svelte';
 // A customer link: behind the user ID and password the business gave them, a customer's own account. Opening and last balance, invoices, payments
 // and orders, all read only. Nothing about it stays in the browser but a session cookie the page cannot read.
 let {token}:{token:string}=$props();
 let page=$state<LinkPage|null>(null);let closed=$state('');let account=$state<LinkAccount|null>(null);
 let login=$state('');let password=$state('');let busy=$state(false);let error=$state('');let tab=$state('invoices');let bill=$state<ERPRecord|null>(null);let pdfBusy=$state(false);
 onMount(()=>{pub<LinkPage>(`/links/${token}?view=1`).then(r=>{page=r.data;if(r.data.visitor)void open()}).catch(e=>closed=(e as Error).message)});
 async function open(){busy=true;error='';try{const {data}=await pub<LinkAccount>(`/links/${token}/account`);account={...data,customer:normalize(data.customer),invoices:data.invoices.map(normalize),payments:data.payments.map(normalize),orders:data.orders.map(normalize)}}catch(e){account=null;error=(e as Error).message}finally{busy=false}}
 async function signIn(e:SubmitEvent){e.preventDefault();busy=true;error='';try{await pub(`/links/${token}/sign-in`,'POST',{way:'customer',login,password});password='';await open()}catch(err){error=(err as Error).message;busy=false}}
 async function signOut(){try{await pub(`/links/x/sign-out`,'POST',{})}finally{account=null;bill=null}}
 // Balances are stored from the business's side: positive means the customer owes it.
 const yours=(v:number,format:(n:number)=>string)=>v>0?`${format(v)} you owe`:v<0?`${format(-v)} due to you`:'Nil';
 let metal=$derived<Metal>(account&&account.invoices.length&&account.invoices.every(r=>r.metal===account!.invoices[0].metal)?account.invoices[0].metal:'Gold');
 let showGold=$derived(!!account&&(account.customer.openingFineGoldMg!==0||account.customer.closingFineGoldMg!==0));
 let showSilver=$derived(!!account&&(account.customer.openingFineSilverMg!==0||account.customer.closingFineSilverMg!==0));
 let amountMetals=$derived(account?Object.keys({...account.customer.openingAmounts,...account.customer.closingAmounts}).filter(m=>account!.customer.openingAmounts?.[m]||account!.customer.closingAmounts?.[m]):[]);
 let fine=$derived(fineLabel(bill?.lines??[]));
 let subtotal=$derived(bill?.lines.reduce((s,l)=>s+l.amountPaise,0)??0);
 async function statement(){if(!account)return;pdfBusy=true;error='';try{const pdf=await import('$lib/pdf');await pdf.exportCustomerStatementPDF(account.customer,account.company,[...account.invoices,...account.payments],{},metal)}catch(e){error=(e as Error).message}finally{pdfBusy=false}}
 async function billPDF(){if(!account||!bill)return;pdfBusy=true;error='';try{const pdf=await import('$lib/pdf');await pdf.exportRecordPDF(bill,account.company,[account.customer],bill.metal as Metal)}catch(e){error=(e as Error).message}finally{pdfBusy=false}}
</script>

{#snippet card(label:string,value:string,strong=false)}<div class="grid gap-0.5 rounded-lg border bg-white p-3"><div class="label">{label}</div><div class={['tabular-nums break-words',strong?'text-lg font-semibold':'font-medium']}>{value}</div></div>{/snippet}
{#if closed}<Closed message={closed}/>
{:else if !page}<div class="grid min-h-dvh place-items-center"><span class="label">Loading…</span></div>
{:else}
<Frame {token} {page}>
 {#if !account}
  <form class="mx-auto my-6 grid w-full max-w-sm gap-3 rounded-lg border bg-white p-5" onsubmit={signIn}>
   <div class="grid justify-items-center gap-1 text-center"><LockKeyhole class="size-6"/><h2 class="text-lg font-semibold">Your account with {page.seller.name}</h2><p class="label">Sign in with the user ID and password the business gave you.</p></div>
   <label class="field"><span class="label">User ID</span><Input bind:value={login} required maxlength={254} autocapitalize="none" autocomplete="username"/></label>
   <label class="field"><span class="label">Password</span><Input bind:value={password} type="password" required maxlength={72} autocomplete="current-password"/></label>
   {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
   <Button type="submit" disabled={busy}>{busy?'Signing in…':'Sign in'}</Button>
   <p class="label text-center">Check the address bar shows {location.host} before typing your password.</p>
  </form>
 {:else}
  <div class="grid gap-4">
   <div class="flex flex-wrap items-center justify-between gap-3"><div class="min-w-0"><h2 class="text-lg font-semibold break-words">{account.customer.businessName||account.customer.name}</h2><p class="label">Your account with {page.seller.name}{page.expiresAt?` · this link ends ${whenLabel(page.expiresAt)}`:''}</p></div>
    <div class="flex gap-2"><Button variant="outline" disabled={pdfBusy} onclick={statement}><FileDown data-icon="inline-start"/>{pdfBusy?'Preparing…':'Statement'}</Button><Button variant="ghost" onclick={signOut}><LogOut data-icon="inline-start"/>Sign out</Button></div></div>
   <section class="grid grid-cols-2 gap-3 lg:grid-cols-4" aria-label="Balances">
    <!-- Each metal's amount stands apart, as the business keeps it. -->
    {#each amountMetals as m (m)}{@render card(`${m} opening balance`,yours(account.customer.openingAmounts?.[m]??0,money))}{@render card(`${m} last balance`,yours(account.customer.closingAmounts?.[m]??0,money),true)}{:else}{@render card('Balance','Nil',true)}{/each}
    {#if showGold}{@render card('Gold fine, opening',yours(account.customer.openingFineGoldMg,grams))}{@render card('Gold fine, last',yours(account.customer.closingFineGoldMg,grams),true)}{/if}
    {#if showSilver}{@render card('Silver fine, opening',yours(account.customer.openingFineSilverMg,grams))}{@render card('Silver fine, last',yours(account.customer.closingFineSilverMg,grams),true)}{/if}
    {#each Object.keys({...account.customer.openingFine,...account.customer.closingFine}) as m (m)}{@render card(`${m} fine, opening`,yours(account.customer.openingFine?.[m]??0,grams))}{@render card(`${m} fine, last`,yours(account.customer.closingFine?.[m]??0,grams),true)}{/each}
   </section>
   {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
   <Tabs.Root bind:value={tab} class="grid gap-3">
    <Tabs.List class="flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Account">
     {#each [['invoices',`Invoices (${account.invoices.length})`],['payments',`Payments (${account.payments.length})`],['orders',`Orders (${account.orders.length})`]] as [value,label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
    </Tabs.List>
    <Tabs.Content value="invoices"><div class="overflow-x-auto rounded-lg border px-2">{#if account.invoices.length}<Table.Root class="data-table w-full"><thead><tr><th>Invoice</th><th>Date</th><th class="num">Fine</th><th class="num">Amount</th><th class="num">Balance due</th><th>Status</th></tr></thead><tbody>
     {#each account.invoices as r (r.id)}<tr><td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={()=>bill=r}>{r.code}</Button><div class="label flex items-center gap-1.5"><span class={['metal-dot',r.metal.toLowerCase()]}></span>{invoiceTypes[r.type]||'Sales'} · {taxLabel(r)}</div></td><td class="whitespace-nowrap">{dateLabel(r.date)}</td><td class="num">{grams(docFine(r))}</td><td class="num">{money(r.amountPaise)}</td><td class="num">{money(r.amountPaise-r.paidPaise)}</td><td><Status value={r.status}/></td></tr>{/each}
    </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">No invoices yet.</p>{/if}</div></Tabs.Content>
    <Tabs.Content value="payments"><div class="overflow-x-auto rounded-lg border px-2">{#if account.payments.length}<Table.Root class="data-table w-full"><thead><tr><th>Payment</th><th>Date</th><th>Paid as</th><th class="num">Balance after</th></tr></thead><tbody>
     {#each account.payments as r (r.id)}<tr><td><div class="font-medium">{r.code}</div><div class="label capitalize">{r.direction}</div></td><td class="whitespace-nowrap">{dateLabel(r.date)}</td><td>{#each paymentParts(r) as p}<div>{p.label}: <span class="tabular-nums">{p.value}</span></div>{/each}</td><td class="num">{r.balance?yours(r.balance.afterPaise,money):'—'}</td></tr>{/each}
    </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">No payments yet.</p>{/if}</div></Tabs.Content>
    <Tabs.Content value="orders"><div class="overflow-x-auto rounded-lg border px-2">{#if account.orders.length}<Table.Root class="data-table w-full"><thead><tr><th>Order</th><th>Date</th><th>Items</th><th>Status</th></tr></thead><tbody>
     {#each account.orders as r (r.id)}<tr><td class="font-medium">{r.code}</td><td class="whitespace-nowrap">{dateLabel(r.date)}</td><td>{r.lines.map(l=>l.description).join(', ')}</td><td>{statusLabels[r.status]||r.status}</td></tr>{/each}
    </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">No orders yet.</p>{/if}</div></Tabs.Content>
   </Tabs.Root>
  </div>
 {/if}
</Frame>

<Dialog.Root open={!!bill} onOpenChange={o=>{if(!o)bill=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">{#if bill}
 <Dialog.Header><Dialog.Title>{bill.code}</Dialog.Title><Dialog.Description>{invoiceTypes[bill.type]||'Sales'} invoice · {taxLabel(bill)} · {dateLabel(bill.date)}{bill.dueDate?` · due ${dateLabel(bill.dueDate)}`:''}</Dialog.Description></Dialog.Header>
 <div class="overflow-x-auto rounded-md border px-2"><LineTable lines={bill.lines} style={lineStyle(bill)}/></div>
 <dl class="ml-auto grid w-full max-w-xs gap-1 tabular-nums">
  {#if fine}<div class="flex justify-between"><dt>Fine</dt><dd>{fine}</dd></div>{/if}
  <div class="flex justify-between"><dt>Subtotal</dt><dd>{money(subtotal)}</dd></div>
  {#if bill.discountPaise}<div class="flex justify-between"><dt>Discount</dt><dd>−{money(bill.discountPaise)}</dd></div>{/if}
  {#if !bill.noTax}{#each gstRows(bill.lines,bill.igst) as x}<div class="flex justify-between"><dt>{x.label}</dt><dd>{money(x.paise)}</dd></div>{/each}{/if}
  <div class="flex justify-between border-t pt-1 font-semibold"><dt>Total</dt><dd>{money(bill.amountPaise)}</dd></div>
  <div class="flex justify-between"><dt>Paid</dt><dd>{money(bill.paidPaise)}</dd></div>
  <div class="flex justify-between font-semibold"><dt>Balance due</dt><dd>{money(bill.amountPaise-bill.paidPaise)}</dd></div>
 </dl>
 {#if bill.notes}<div><div class="label">Notes</div><p class="whitespace-pre-wrap">{bill.notes}</p></div>{/if}
 <div class="flex justify-end"><Button variant="outline" disabled={pdfBusy} onclick={billPDF}><FileDown data-icon="inline-start"/>{pdfBusy?'Preparing…':'PDF'}</Button></div>
{/if}</Dialog.Content></Dialog.Root>
{/if}
