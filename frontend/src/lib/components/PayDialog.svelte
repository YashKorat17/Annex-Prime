<script lang="ts">
 import { Banknote } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { blankRecord, changeNotes, money, noteValues, notesLabel, today, type ERPRecord, type PayPart } from '$lib/types';
 // Taking payment for a bill: cash, UPI or both. The cash counter adds up the notes taken and works out the change;
 // what the bill needs is paid and the rest goes back. Taking less leaves the rest on the customer's balance.
 let {open=$bindable(),invoice,pay}:{open:boolean;invoice:ERPRecord;pay:(payment:ERPRecord)=>Promise<unknown>}=$props();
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
  <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Pay by">{#each [['cash','Cash'],['upi','UPI'],['both','Cash and UPI']] as [value,label]}<label class="choice"><input type="radio" class="sr-only" {value} bind:group={mode}/>{label}</label>{/each}</div>
  {#if mode!=='cash'}<label class="field"><span class="label">UPI amount (₹)</span><Input type="number" min="0" max={due/100} step="0.01" placeholder={mode==='upi'?String(due/100):'0.00'} bind:value={upi} onkeydown={nextField}/></label>{/if}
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
