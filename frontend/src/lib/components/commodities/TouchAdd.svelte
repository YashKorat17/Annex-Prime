<script lang="ts">
 import { untrack } from 'svelte';
 import { Check, FlaskConical } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { searchRecords } from '$lib/api';
 import { addPiece, keepGiven, lastGiven } from '$lib/touch.svelte';
 import { canWrite, grams, percent, today } from '$lib/types';
 import { titleWords } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import Combobox from '../general/Combobox.svelte';
 import TouchPlaces from './TouchPlaces.svelte';
 import TouchSlip from './TouchSlip.svelte';
 // Add sample on the Purity Counter: something given for purity that is on no invoice. It is a customer's own piece, whose purity is only
 // kept, or goods of the company's stock, which move to the purity they are found to have. When the purity is known already, it is
 // entered here at once.
 let {open=$bindable(false),store,added}:{open?:boolean;store:WorkspaceStore;added:()=>void}=$props();
 type From='piece'|'stock';
 // Goods of the stock are for whoever may change products, as the sample leaves the stock.
 let canStock=$derived(canWrite(store.user?.role??'','products'));
 let from=$state<From>('piece');let customer=$state('');let name=$state('');let lot=$state('');let weight=$state<number>();
 let place=$state(lastGiven().place??'');let sample=$state<number>();let purity=$state<number>();let stockAt=$state<number>();
 let given=$state(today());let note=$state('');let photos=$state<string[]>([]);let uploading=$state(false);let busy=$state(false);let error=$state('');
 $effect(()=>{if(open)untrack(()=>{customer='';name='';lot='';weight=undefined;sample=undefined;purity=undefined;stockAt=undefined;given=today();note='';photos=[];error='';
  void store.need(canStock?['customers','products']:['customers']).catch(e=>{error=(e as Error).message})})});
 let customers=$derived(store.view.filter(r=>r.kind==='customers').map(c=>({value:c.id,label:c.name+(c.businessName?` · ${c.businessName}`:''),hint:[c.phones[0],c.code].filter(Boolean).join(' · '),text:`${c.name} ${c.businessName} ${c.phones.join(' ')} ${c.code} ${c.city}`,exact:[c.code]})));
 // One choice for each product at each purity it has in stock.
 let lots=$derived(store.view.filter(r=>r.kind==='products').flatMap(p=>p.stocks.filter(s=>s.weightMg>0).map(s=>({value:`${p.id}|${s.touchBps}`,label:`${p.name} · ${percent(s.touchBps)}`,hint:`${p.code} · ${grams(s.weightMg)} in stock`,text:`${p.name} ${p.code} ${p.qrCode} ${p.category} ${s.touchBps/100}`,exact:[p.qrCode,p.code].filter(Boolean),mg:s.weightMg}))));
 const searchLots=(q:string)=>searchRecords(q,'products').then(found=>found.flatMap(p=>lots.filter(o=>o.value.startsWith(`${p.id}|`)).map(o=>o.value)));
 let held=$derived(lots.find(o=>o.value===lot)?.mg??0);
 // The whole of the stock at that purity is what is given, until another weight is typed.
 const pickLot=()=>{weight=held?held/1000:undefined};
 const mg=(v?:number)=>Math.round((v||0)*1000),bps=(v?:number)=>Math.round((v||0)*100);
 const inRange=(v:number)=>v>=1&&v<=10000;
 let problem=$derived(mg(weight)<0||mg(sample)<0?'A weight cannot be less than nothing.':from==='stock'&&lot&&mg(weight)>held?`Only ${grams(held)} is in stock.`:mg(weight)&&mg(sample)>mg(weight)?'The sample weighs more than the piece.':purity!==undefined&&purity!==null&&!inRange(bps(purity))||from==='stock'&&purity&&stockAt&&!inRange(bps(stockAt))?'A purity is between 0.01 and 100%.':'');
 let ready=$derived(!!place&&!uploading&&!busy&&!problem&&(from==='stock'?!!lot&&mg(weight)>0:!!name.trim()));
 async function save(){if(!ready)return;busy=true;error='';const [productId,at]=lot.split('|');
  try{const r=await addPiece({metal:store.metal,weightMg:mg(weight),test:{placeId:place,weightMg:mg(sample),given:given||today(),...(note.trim()?{note:note.trim()}:{}),...(photos.length?{images:photos}:{})},
    ...(from==='stock'?{productId,fromBps:Number(at)}:{description:titleWords(name),...(customer?{customerId:customer}:{})}),...(purity?{touchBps:bps(purity),...(from==='stock'&&stockAt?{stockBps:bps(stockAt)}:{})}:{})});
   keepGiven({place});toast.success(r.message);open=false;added()}
  catch(e){error=(e as Error).message}finally{busy=false}}
</script>

<Dialog.Root bind:open><Dialog.Content class="gap-5 sm:max-w-xl">
 <Dialog.Header><Dialog.Title class="flex items-center gap-2 text-xl tracking-tight"><FlaskConical class="size-5"/>Add sample</Dialog.Title><Dialog.Description>For a piece that is on no invoice. It waits on this page until its purity comes.</Dialog.Description></Dialog.Header>
 <section class="grid gap-3" aria-label="What is given">
  {#if canStock}<ToggleGroup.Root type="single" variant="outline" aria-label="What is given" value={from} onValueChange={v=>{if(v)from=v as From}}><ToggleGroup.Item value="piece">Customer’s piece</ToggleGroup.Item><ToggleGroup.Item value="stock">From stock</ToggleGroup.Item></ToggleGroup.Root>{/if}
  {#if from==='stock'}
   <div class="grid gap-3 sm:grid-cols-[minmax(0,1fr)_9rem]">
    <div class="field"><span class="label">Product and its purity in stock</span><Combobox label="Product in stock" placeholder="Name, code or purity" options={lots} search={searchLots} bind:value={lot} onchange={pickLot}/></div>
    <label class="field"><span class="label">Weight (g)</span><Input class="text-right" type="number" inputmode="decimal" min="0.001" step="0.001" placeholder="0.000" bind:value={weight}/></label>
   </div>
   <p class="label">This weight moves to the purity that is found, in stock and on its rack.</p>
  {:else}
   <div class="field"><span class="label">Customer (optional)</span><Combobox label="Customer" placeholder="Start typing a name or phone" options={customers} bind:value={customer}/></div>
   <div class="grid gap-3 sm:grid-cols-[minmax(0,1fr)_9rem]">
    <label class="field"><span class="label">What it is</span><Input maxlength={120} autocomplete="off" placeholder="e.g. old chain" bind:value={name}/></label>
    <label class="field"><span class="label">Weight (g), optional</span><Input class="text-right" type="number" inputmode="decimal" min="0" step="0.001" placeholder="0.000" bind:value={weight}/></label>
   </div>
  {/if}
 </section>
 <TouchPlaces bind:place/>
 <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
  <label class="field"><span class="label">Sample weight (g)</span><Input class="text-right" type="number" inputmode="decimal" min="0" step="0.001" placeholder="0.000" bind:value={sample}/></label>
  <label class="field"><span class="label">Purity (%), if known</span><Input class="text-right" type="number" inputmode="decimal" min="0.01" max="100" step="0.01" placeholder="0.00" bind:value={purity}/></label>
  {#if from==='stock'}<label class="field"><span class="label">Stored in stock at (%)</span><Input class="text-right" type="number" inputmode="decimal" min="0.01" max="100" step="0.01" disabled={!purity} placeholder={purity?purity.toFixed(2):'0.00'} bind:value={stockAt}/></label>{/if}
 </div>
 <TouchSlip bind:given bind:note bind:photos bind:uploading bind:error {store}/>
 {#if problem||error}<p class="text-destructive text-sm" role="alert">{problem||error}</p>{/if}
 <Dialog.Footer><Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="button" disabled={!ready} onclick={save}><Check data-icon="inline-start"/>{busy?'Saving…':purity?'Save sample and purity':'Save sample'}</Button></Dialog.Footer>
</Dialog.Content></Dialog.Root>
