<script lang="ts">
 import QRCode from 'qrcode';
 import { Banknote, QrCode } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { blankRecord, changeNotes, money, noteValues, notesLabel, today, upiLink, type Company, type ERPRecord, type PayPart } from '$lib/types';
 // Taking payment for a bill: cash, UPI or both. The cash counter adds up the notes taken and works out the change;
 // what the bill needs is paid and the rest goes back. Taking less leaves the rest on the customer's balance.
 // Paid by UPI, the dialog shows a QR code for the UPI amount, paid into the business's UPI ID (Settings → Business), for the
 // buyer to scan with any UPI app; with no UPI ID saved it says where to add one.
 let {open=$bindable(),invoice,pay,company}:{open:boolean;invoice:ERPRecord;pay:(payment:ERPRecord)=>Promise<unknown>;company:Company}=$props();
 let due=$derived(invoice.amountPaise-invoice.paidPaise);
 let mode=$state<'cash'|'upi'|'both'>('cash');let upi=$state<number|undefined>();let other=$state<number|undefined>();
 let counts=$state<Record<number,number|undefined>>({});
 let busy=$state(false);let error=$state('');
 let upiPaise=$derived(mode==='cash'?0:Math.min(mode==='upi'&&upi===undefined?due:Math.round((upi||0)*100),due));
 let notes=$derived(mode==='upi'?[]:[...noteValues.filter(n=>counts[n]).map(n=>({valuePaise:n*100,count:Math.round(counts[n]!)})),...(other?[{valuePaise:Math.round(other*100),count:1}]:[])]);
 let counted=$derived(notes.reduce((s,n)=>s+n.valuePaise*n.count,0));
 let cashPaise=$derived(Math.min(counted,due-upiPaise));
 let change=$derived(counted-cashPaise);
 let left=$derived(due-upiPaise-cashPaise);
 let back=$derived(changeNotes(change));
 let upiId=$derived((company.upi??'').trim());
 let qr=$state('');
 $effect(()=>{const link=mode!=='cash'&&upiId&&upiPaise>0?upiLink(upiId,company.name,upiPaise,invoice.code):'';if(!link){qr='';return}let live=true;void QRCode.toDataURL(link,{width:320,margin:1,errorCorrectionLevel:'M'}).then(x=>{if(live)qr=x}).catch(()=>{if(live)qr=''});return()=>{live=false}});
 // Enter moves down the counter, so a pile of notes can be typed without the mouse.
 function nextField(e:KeyboardEvent){if(e.key!=='Enter')return;e.preventDefault();const all=[...(e.currentTarget as HTMLElement).closest('form')!.querySelectorAll<HTMLInputElement>('input[type=number]')];all[all.indexOf(e.currentTarget as HTMLInputElement)+1]?.focus()}
 const row=(amountPaise:number,method:string):PayPart=>({mode:'cash',amountPaise,method,fineMg:0,ratePaise:0});
 async function take(e:SubmitEvent){e.preventDefault();error='';
  const parts=[...(upiPaise?[row(upiPaise,'UPI')]:[]),...(cashPaise?[row(cashPaise,'Cash')]:[])];
  if(!parts.length){error='Enter what the customer gave.';return}
  if(notes.some(n=>n.count<1||n.valuePaise<1)){error='Counts and amounts must be above zero.';return}
  busy=true;try{await pay({...blankRecord('payments'),metal:invoice.metal,customerId:invoice.customerId,invoiceId:invoice.id,parts,cash:notes,returnPaise:change,date:today()});open=false}catch(err){error=(err as Error).message}finally{busy=false}}
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl"><Dialog.Header><Dialog.Title>Take payment</Dialog.Title><Dialog.Description>{invoice.code} · {invoice.customerName}</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={take}>
  <div class="sum-row rounded-md bg-muted px-3 py-2.5"><span>Due on this bill</span><strong class="text-xl">{money(due)}</strong></div>
  <ToggleGroup.Root type="single" variant="outline" size="sm" value={mode} onValueChange={v=>{if(v)mode=v as typeof mode}} aria-label="Pay by">{#each [['cash','Cash'],['upi','UPI'],['both','Cash and UPI']] as [value,label]}<ToggleGroup.Item {value} class="px-3">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
  {#if mode!=='cash'}<label class="field"><span class="label">UPI amount (₹)</span><Input type="number" min="0" max={due/100} step="0.01" placeholder={mode==='upi'?String(due/100):'0.00'} bind:value={upi} onkeydown={nextField}/></label>
   {#if !upiId}<p class="label flex items-center gap-2 rounded-md border border-dashed px-3 py-2 text-sm"><QrCode class="size-4 shrink-0"/>Add your UPI ID under Settings → Business to show a QR code the buyer can scan here.</p>
   {:else if upiPaise>0}<div class="grid justify-items-center gap-1.5 rounded-md border px-3 py-3 text-center">
    {#if qr}<img src={qr} alt={`UPI QR code to pay ${money(upiPaise)} to ${company.name}`} class="size-48 sm:size-56" width="224" height="224"/>{:else}<div class="size-48 animate-pulse rounded bg-muted sm:size-56"></div>{/if}
    <p class="font-semibold tabular-nums">Scan to pay {money(upiPaise)}</p>
    <p class="label text-xs break-all">{upiId} · any UPI app · {invoice.code}</p>
    <p class="label text-xs">Check the money reached you, then take it here.</p>
   </div>{/if}
  {/if}
  {#if mode!=='upi'}<fieldset class="grid gap-2"><legend class="label mb-1.5">Cash counter: how many of each note</legend>
   <div class="grid gap-x-5 gap-y-2 sm:grid-cols-2">
    {#each noteValues as n}<label class="grid grid-cols-[3.5rem_1fr_6rem] items-center gap-2"><span class="font-medium tabular-nums">₹{n}</span><Input aria-label={`Number of ₹${n}`} type="number" min="0" step="1" placeholder="0" bind:value={counts[n]} onkeydown={nextField}/><span class="label text-right tabular-nums">{counts[n]?money(Math.round(counts[n]!)*n*100):''}</span></label>{/each}
    <label class="grid grid-cols-[3.5rem_1fr_6rem] items-center gap-2"><span class="font-medium">Other</span><Input aria-label="Other cash (₹)" type="number" min="0" step="0.01" placeholder="₹" bind:value={other} onkeydown={nextField}/><span></span></label>
   </div>
  </fieldset>{/if}
  <dl class="grid gap-1.5 rounded-md border px-3 py-2.5">
   {#if upiPaise}<div class="sum-row"><dt>UPI</dt><dd>{money(upiPaise)}</dd></div>{/if}
   {#if mode!=='upi'}<div class="sum-row"><dt>Cash counted</dt><dd>{money(counted)}</dd></div>{/if}
   {#if change>0}<div class="sum-row text-base font-semibold"><dt>Return to customer</dt><dd>{money(change)}</dd></div><p class="label">{notesLabel(back.notes)}{back.left?`${back.notes.length?' + ':''}${money(back.left)}`:''}</p>{/if}
   {#if left>0}<div class="sum-row font-semibold"><dt>Stays on their balance</dt><dd>{money(left)}</dd></div>{/if}
   {#if change===0&&left===0}<div class="sum-row font-semibold"><dt>Paid in full</dt><dd>Nothing to return</dd></div>{/if}
  </dl>
  {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
  <div class="flex flex-wrap justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>open=false}>Pay later</Button><Button type="submit" disabled={busy}><Banknote data-icon="inline-start"/>{busy?'Saving…':`Take ${money(upiPaise+cashPaise)}`}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
