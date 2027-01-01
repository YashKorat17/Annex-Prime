<script lang="ts">
 import { untrack } from 'svelte';
 import { Check } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { answered, billedAt, canStockOnly, keepsStock, keptAt, stockWith, touchPicks, type StockTyped, type TouchAnswer, type TouchBill, type TouchLine, type TouchPick } from '$lib/touch.svelte';
 import { percent, today, type TouchTest } from '$lib/types';
 import StockAt from './StockAt.svelte';
 import TouchEffects from './TouchEffects.svelte';
 // A purity that came back is corrected on the Purity Counter: what it changes, and where, stands under it before it can be saved.
 let {bill,line,test,busy=false,save,close}:{bill:TouchBill;line:TouchLine;test:TouchTest;busy?:boolean;save:(row:TouchAnswer,pick:TouchPick)=>Promise<boolean>;close:()=>void}=$props();
 const was=untrack(()=>({purity:test.touchBps?test.touchBps/100:undefined,done:test.done||today(),note:test.note??''}));
 let purity=$state<number|null|undefined>(was.purity);let stock=$state<StockTyped>();let only=$state(untrack(()=>!!test.stockOnly));let done=$state(was.done);let note=$state(was.note);
 let pick=$state<TouchPick>('avg');let ready=$state(false);
 const bps=(v?:number|null)=>Math.round((v||0)*100),inRange=(v:number)=>v>=1&&v<=10000;
 let keeps=$derived(keepsStock(bill,line));
 // The purity the product takes with this one, and what stock then keeps it at.
 let found=$derived(answered(line.tests.map(t=>t.id===test.id?bps(purity):t.done?t.touchBps??0:undefined),pick,line.tests.some(t=>!!t.wasBps),bps(purity)));
 let stockAt=$derived(keeps?stockWith(found,keptAt(line,found),stock):0);
 let problem=$derived(purity&&!inRange(bps(purity))||stockAt&&!inRange(stockAt)?'A purity is between 0.01 and 100%.':'');
 let changed=$derived(bps(purity)!==bps(was.purity)||!!stockAt&&stockAt!==(line.stockTouchBps||line.touchBps)||only!==!!test.stockOnly||done!==was.done||note.trim()!==was.note||pick!=='avg');
 let row=$derived<TouchAnswer>({invoiceId:bill.own?'':bill.id,testId:test.id,touchBps:bps(purity),...(stockAt?{stockBps:stockAt}:{}),...(canStockOnly(bill,line)?{stockOnly:only}:{}),done,note:note.trim()});
 let asks=$derived(purity&&!problem&&changed?[row]:[]);
 async function send(){if(!asks.length||!ready||busy)return;if(await save(row,pick))close()}
</script>

<Dialog.Root open onOpenChange={v=>{if(!v)close()}}><Dialog.Content class="sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Change this purity</Dialog.Title><Dialog.Description><span translate="no">{test.name||line.description}{bill.own?'':` · ${bill.code}`}</span>{#if test.touchBps}, {percent(test.touchBps)}{/if}</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={e=>{e.preventDefault();void send()}}>
  <div class="grid grid-cols-2 gap-3">
   {#if canStockOnly(bill,line)}<label class="field"><span class="label">The purity changes</span><NativeSelect class="h-11 w-full [&>select]:h-11" bind:value={()=>only?'stock':'both',v=>only=v==='stock'}><option value="both">Invoice and stock</option><option value="stock">Only stock</option></NativeSelect></label>{/if}
   <label class={['field',(bill.own||!canStockOnly(bill,line))&&'col-span-2']}><span class="label">{bill.own?'Purity (%)':only?'Purity found (%)':'Invoice purity (%)'}</span><Input class="h-11 text-right text-lg font-semibold tabular-nums" type="number" inputmode="decimal" min="0.01" max="100" step="0.01" placeholder="0.00" bind:value={purity}/></label>
   {#if keeps}<StockAt big {found} kept={keptAt(line,found)} bind:typed={stock}/>{/if}
   <label class="field"><span class="label">Came on</span><Input type="date" min={test.given} max={today()} bind:value={done}/></label>
   <label class="field"><span class="label">Note</span><Input maxlength={300} placeholder="e.g. slip number" bind:value={note}/></label>
   {#if line.tests.length>1}<label class="field col-span-2"><span class="label">Several places: the product takes</span><NativeSelect class="w-full" bind:value={pick}>{#each touchPicks as [v,name] (v)}<option value={v}>{name}</option>{/each}</NativeSelect></label>{/if}
  </div>
  {#if only}<p class="label tabular-nums"><span>The invoice stays at</span> {percent(billedAt(line))}</p>{/if}
  {#if problem}<p class="text-destructive text-sm" role="alert">{problem}</p>{/if}
  {#if changed}<TouchEffects rows={asks} {pick} bind:ready/>{/if}
  <Dialog.Footer><Button type="button" variant="ghost" onclick={close}>Cancel</Button><Button type="submit" disabled={!asks.length||!ready||busy}><Check data-icon="inline-start"/>{busy?'Saving…':'Save purity'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
