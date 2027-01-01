<script lang="ts">
 import { untrack } from 'svelte';
 import { Check } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api, recordsByIds, type Reply } from '$lib/api';
 import { billedAt, canStockOnly, editPiece, saveTouches, type TouchBill, type TouchLine } from '$lib/touch.svelte';
 import { percent, today, type TouchTest } from '$lib/types';
 import { titleWords } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import Combobox from '../general/Combobox.svelte';
 import TouchPlaces from './TouchPlaces.svelte';
 // A sample that waits is corrected on the Purity Counter: what it is called, where and when it was given, and what it weighs. A customer's
 // piece on no invoice is called what is typed here. Any other sample is of a product, which keeps its name on its bills and in stock: the
 // name typed here is the sample's own, for the counter and the place's slip.
 let {bill,line,test,store,saved,close}:{bill:TouchBill;line:TouchLine;test:TouchTest;store:WorkspaceStore;saved:()=>Promise<unknown>|void;close:()=>void}=$props();
 const piece=untrack(()=>!!bill.own&&!line.productId),first=untrack(()=>({name:piece?line.description:test.name??'',weight:line.weightMg?line.weightMg/1000:undefined,sample:test.weightMg?test.weightMg/1000:undefined,before:!!test.before,customer:bill.customerId??''}));
 let name=$state(first.name);let customer=$state(first.customer);let weight=$state<number|null|undefined>(first.weight);let place=$state(untrack(()=>test.placeId));
 let sample=$state<number|null|undefined>(first.sample);let before=$state(first.before);let given=$state(untrack(()=>test.given));let note=$state(untrack(()=>test.note??''));
 let only=$state(untrack(()=>line.tests.some(t=>t.stockOnly)));
 let busy=$state(false);let error=$state('');
 $effect(()=>{if(piece)untrack(()=>void store.need(['customers']).catch(e=>{error=(e as Error).message}))});
 let customers=$derived(piece?store.view.filter(r=>r.kind==='customers').map(c=>({value:c.id,label:c.name+(c.businessName?` · ${c.businessName}`:''),hint:[c.phones[0],c.code].filter(Boolean).join(' · '),text:`${c.name} ${c.businessName} ${c.phones.join(' ')} ${c.code} ${c.city}`,exact:[c.code]})):[]);
 const mg=(v?:number|null)=>Math.round((v||0)*1000);
 // What the sample may weigh: no more than what it was taken from.
 let whole=$derived(bill.own?mg(weight):line.weightMg);
 let problem=$derived(mg(weight)<0||mg(sample)<0?'A weight cannot be less than nothing.':whole&&mg(sample)>whole?'The sample weighs more than the piece.':piece&&!name.trim()?'Enter what the piece is.':bill.own&&!piece&&!mg(weight)?'Enter how much of the stock was given for purity.':'');
 let reweighed=$derived(mg(sample)!==test.weightMg||before!==first.before);
 async function save(e:SubmitEvent){e.preventDefault();if(busy||problem||!place)return;busy=true;error='';
  const own=name.trim(),day=given||today();
  try{
   let r:Reply;
   if(bill.own)r=await editPiece(bill.id,{customerId:piece?customer:'',description:piece?(own===first.name?own:titleWords(own)):line.description,weightMg:mg(weight),test:{placeId:place,weightMg:mg(sample),given:day,note:note.trim(),name:piece?'':own}});
   // Another weight changes what the invoice moves in stock, and with Before Remove what it bills: the invoice is saved anew with it, as
   // its own form would. Anything else is the sample's alone, and leaves the invoice as it was posted.
   else if(reweighed){const [inv]=await recordsByIds('invoices',[bill.id]);if(!inv)throw new Error('This invoice was deleted or settled');
    r=await api<Reply>(`/records/invoices/${bill.id}`,'PATCH',{...inv,lines:inv.lines.map(l=>l.tests?.some(t=>t.id===test.id)?{...l,tests:l.tests.map(t=>t.id===test.id?{...t,name:own,placeId:place,weightMg:mg(sample),before,given:day,note:note.trim(),stockOnly:only}:t.done?t:{...t,stockOnly:only})}:l)})}
   else r=await saveTouches([{invoiceId:bill.id,testId:test.id,name:own,placeId:place,given:day,note:note.trim(),...(canStockOnly(bill,line)?{stockOnly:only}:{})}]);
   toast.success(bill.own||!reweighed?r.message:'Sample saved');void store.refresh();await saved();close()}
  catch(err){error=(err as Error).message}finally{busy=false}}
</script>

<Dialog.Root open onOpenChange={v=>{if(!v)close()}}><Dialog.Content class="sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Edit sample</Dialog.Title><Dialog.Description><span translate="no">{line.description}{bill.own?'':` · ${bill.code}`}</span></Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={save}>
  <label class="field"><span class="label">{piece?'What it is':'Name of the sample (optional)'}</span><Input maxlength={120} autocomplete="off" placeholder={piece?'e.g. old chain':line.description} bind:value={name}/>{#if !piece}<span class="label">Only this page and the slip call it so; the product keeps its name.</span>{/if}</label>
  {#if piece}<div class="field"><span class="label">Customer (optional)</span><Combobox label="Customer" placeholder="Start typing a name or phone" options={customers} bind:value={customer}/></div>{/if}
  <TouchPlaces bind:place/>
  <div class="grid grid-cols-2 gap-3">
   {#if bill.own}<label class="field"><span class="label">{piece?'Weight (g), optional':'Weight (g)'}</span><Input class="text-right" type="number" inputmode="decimal" min="0" step="0.001" placeholder="0.000" bind:value={weight}/></label>{/if}
   <label class="field"><span class="label">Sample weight (g)</span><Input class="text-right" type="number" inputmode="decimal" min="0" step="0.001" placeholder="0.000" bind:value={sample}/></label>
   {#if !bill.own}<div class="field"><span class="label">Comes off</span><ToggleGroup.Root type="single" variant="outline" aria-label="Sample weight comes off" value={before?'before':'after'} onValueChange={v=>{if(v)before=v==='before'}}><ToggleGroup.Item value="after" title="After Remove: only stock is less">After</ToggleGroup.Item><ToggleGroup.Item value="before" title="Before Remove: invoice and stock are less">Before</ToggleGroup.Item></ToggleGroup.Root></div>{/if}
   <label class="field"><span class="label">Given on</span><Input type="date" max={today()} bind:value={given}/></label>
   <label class={['field',!bill.own&&'col-span-2']}><span class="label">Note (optional)</span><Input maxlength={300} placeholder="e.g. slip number" bind:value={note}/></label>
  </div>
  {#if canStockOnly(bill,line)}<div class="field"><span class="label">When its purity comes, it changes</span><ToggleGroup.Root type="single" variant="outline" aria-label="What the purity changes" value={only?'stock':'both'} onValueChange={v=>{if(v)only=v==='stock'}}><ToggleGroup.Item value="both">Invoice and stock</ToggleGroup.Item><ToggleGroup.Item value="stock">Only stock</ToggleGroup.Item></ToggleGroup.Root>{#if only}<span class="label tabular-nums"><span>The invoice stays at</span> {percent(billedAt(line))}</span>{/if}</div>{/if}
  {#if reweighed&&(bill.own?!piece:true)}<p class="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm text-amber-800">{bill.own?'Stock changes by the difference in weight.':bill.status==='draft'?'The invoice is Pending: its weight changes with this, and no stock moves yet.':before||first.before?'The invoice’s weight, amount, balance and stock change with this.':'The stock changes by the difference in weight; the invoice’s amount stays.'}</p>{/if}
  {#if problem||error}<p class="text-destructive text-sm" role="alert">{problem||error}</p>{/if}
  <Dialog.Footer><Button type="button" variant="ghost" onclick={close}>Cancel</Button><Button type="submit" disabled={busy||!!problem||!place}><Check data-icon="inline-start"/>{busy?'Saving…':'Save sample'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
