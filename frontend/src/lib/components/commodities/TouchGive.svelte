<script module lang="ts">
 import type { TouchTest } from '$lib/types';
 /** One sample as it goes on its line. plusBps: the points its goods are kept in stock at above or below their purity; none said of goods
  * that go out, or that are not in products. */
 export interface Given { test: TouchTest; plusBps?: number }
</script>
<script lang="ts">
 import { untrack } from 'svelte';
 import { Check, FlaskConical, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { keepGiven, lastGiven, placeName, points, pointsOf } from '$lib/touch.svelte';
 import { grams, inStockMg, percent, samplesMg, today, type Line } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import TouchPlaces from './TouchPlaces.svelte';
 import TouchSlip from './TouchSlip.svelte';
 // Give for purity on an invoice's form: the ticked products go to one place at a time, each with the weight of its own sample and how that
 // weight counts. Many products for many places are given a few at a time: every line shows where it has gone already, and the window stays
 // open while some have not. What is given is on the form at once (give), and is saved with the invoice.
 // Goods that come in may be kept in stock some points above or below the purity they are billed at: 50.50 with 0.50 is in stock at 51.00.
 // A customer's goods often come with a purity the invoice is made at, and the sample only checks it: what it finds is then for stock alone
 // (only), and the invoice stays at the customer's purity.
 // out: the bill takes stock out. picked: the lines ticked on the form.
 let {open=$bindable(false),lines,picked=[],out,store,give,takeBack}:{open?:boolean;lines:Line[];picked?:number[];out:boolean;store?:WorkspaceStore;give:(rows:Map<number,Given>)=>void;takeBack:(line:number,test:number)=>void}=$props();
 // The place and the way chosen last stand ready the next time.
 const last=lastGiven();
 let place=$state(last.place??'');let before=$state(!!last.before);let only=$state(!!last.stockOnly);
 let ticked=$state<number[]>([]);let each=$state<number>();let eachPlus=$state<number>();
 let own=$state<Record<number,{weight?:number;before?:boolean;plus?:number}>>({});
 let given=$state(today());let note=$state('');let photos=$state<string[]>([]);let uploading=$state(false);let error=$state('');
 const keeps=(l:Line)=>!out&&!!l.productId;
 const onlyOf=(l:Line)=>only&&keeps(l)&&!!l.touchBps;
 // Nothing typed yet, but for the points the lines have already.
 function fresh(){own=Object.fromEntries(lines.flatMap((l,i)=>keeps(l)&&pointsOf(l)?[[i,{plus:pointsOf(l)/100}]]:[]));each=undefined;eachPlus=undefined;note='';photos=[]}
 $effect(()=>{if(open)untrack(()=>{error='';given=today();fresh();ticked=picked.length?[...picked]:lines.length===1?[0]:[]})});
 const ways:[boolean,string,string][]=[[false,'After Remove','The invoice keeps its weight. Only stock is less by the sample.'],[true,'Before Remove','The sample comes off the invoice’s weight and off stock.']];
 const mgOf=(i:number)=>Math.round((own[i]?.weight??each??0)*1000);
 const beforeOf=(i:number)=>own[i]?.before??before;
 const plusOf=(i:number)=>keeps(lines[i])?Math.round((own[i]?.plus??eachPlus??0)*100):0;
 // What giving line i now leaves on the invoice and moves in stock, all its samples counted.
 const after=(i:number)=>{const mg=mgOf(i),was=beforeOf(i),net=lines[i].netWeightMg-(was?mg:0);return {net,stock:inStockMg({tests:[...(lines[i].tests??[]),{id:'',placeId:'',weightMg:mg,before:was,given:''}]},net,out)}};
 const problem=(i:number)=>{const mg=mgOf(i),a=after(i),l=lines[i],plus=plusOf(i),at=l.touchBps+plus;
  return mg<0?'A sample cannot weigh less than nothing.':a.net<1||samplesMg(l,false)+(beforeOf(i)?0:mg)>a.net?'Its samples weigh more than the product.':(l.tests?.length??0)>=10?'A product goes to up to 10 places.':Math.abs(plus)>5000?'Points for stock are up to 50 above or below the purity.':l.touchBps&&(at<1||at>10000)?'Stock keeps goods at a purity of 0.01–100%.':''};
 const tick=(i:number,on:boolean)=>{ticked=on?[...new Set([...ticked,i])].sort((a,b)=>a-b):ticked.filter(x=>x!==i)};
 const number=(e:Event)=>{const v=(e.currentTarget as HTMLInputElement).valueAsNumber;return Number.isNaN(v)?undefined:v};
 let anyKeeps=$derived(lines.some(keeps));
 let anyBilled=$derived(lines.some(l=>keeps(l)&&!!l.touchBps));
 const uses:[boolean,string,string][]=[[false,'Invoice and stock','The invoice, the balance and the stock take the purity that comes.'],[true,'Only stock','The invoice keeps the purity the customer gave. Only stock takes the one that comes.']];
 let ready=$derived(!!place&&ticked.length>0&&!uploading&&!ticked.some(i=>problem(i)));
 let left=$derived(lines.filter((l,i)=>!l.tests?.length&&!ticked.includes(i)).length);
 const many=(n:number,one:string)=>`${n} ${one}${n===1?'':'s'}`;
 function send(){if(!ready)return;
  const rows=new Map(ticked.map(i=>[i,{test:{id:'',placeId:place,weightMg:mgOf(i),before:beforeOf(i),given:given||today(),...(note.trim()?{note:note.trim()}:{}),...(photos.length?{images:[...photos]}:{}),...(onlyOf(lines[i])?{stockOnly:true}:{})},...(keeps(lines[i])?{plusBps:plusOf(i)}:{})} as Given]));
  keepGiven({place,before,...(anyBilled?{stockOnly:only}:{})});
  const rest=left;give(rows);
  toast.success(`${many(rows.size,'product')} given to ${placeName(place)}`,{description:'Saved with the invoice.'});
  ticked=[];fresh();
  // Nothing left to give: the window has done its work.
  if(!rest)open=false}
 // The products' columns: with the points for stock when goods come in.
 let columns=$derived(anyKeeps?'sm:grid-cols-[auto_minmax(0,1fr)_6.5rem_6.5rem_8.5rem]':'sm:grid-cols-[auto_minmax(0,1fr)_7rem_8.5rem]');
</script>

{#snippet choice(on:boolean,name:string,about:string,choose:()=>void)}<button type="button" role="radio" aria-checked={on} class={['press grid content-start gap-1 rounded-lg border p-3 text-left',on?'border-primary ring-1 ring-primary':'hover:bg-muted']} onclick={choose}><span class="flex items-center justify-between gap-2 font-medium">{name}{#if on}<Check class="size-4 text-primary"/>{/if}</span><span class="label">{about}</span></button>{/snippet}

<Dialog.Root bind:open><Dialog.Content class="gap-5 sm:max-w-2xl">
 <Dialog.Header><Dialog.Title class="flex items-center gap-2 text-xl tracking-tight"><FlaskConical class="size-5"/>Give for purity</Dialog.Title><Dialog.Description>Tick the products, choose the place and give. Give the rest to another place after that.</Dialog.Description></Dialog.Header>
 <TouchPlaces bind:place/>
 <section class="grid gap-2.5" aria-label="Weight of the samples">
  <h3 class="font-medium">Sample weight comes off</h3>
  <div class="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="Sample weight comes off">
   {#each ways as [value,name,about] (name)}{@render choice(before===value,name,about,()=>{before=value;for(const k in own)own[k].before=undefined})}{/each}
  </div>
 </section>
 {#if anyBilled}<section class="grid gap-2.5" aria-label="What the purity changes">
  <h3 class="font-medium">When the purity comes, it changes</h3>
  <div class="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="When the purity comes, it changes">
   {#each uses as [value,name,about] (name)}{@render choice(only===value,name,about,()=>only=value)}{/each}
  </div>
 </section>{/if}
 <section class="grid gap-2" aria-label="Products">
  <div class="flex flex-wrap items-end justify-between gap-x-4 gap-y-2"><label class="flex items-center gap-2 font-medium"><Checkbox aria-label="Tick every product" checked={ticked.length===lines.length} indeterminate={ticked.length>0&&ticked.length<lines.length} onCheckedChange={v=>ticked=v?lines.map((_,i)=>i):[]}/>Products</label>
   {#if lines.length>1}<div class="flex flex-wrap gap-x-4 gap-y-2"><label class="flex items-center gap-2"><span class="label">Same weight for each (g)</span><Input class="h-8 w-24 text-right" type="number" inputmode="decimal" min="0" step="0.001" placeholder="0.000" bind:value={each}/></label>
    {#if anyKeeps}<label class="flex items-center gap-2"><span class="label">Same stock + / − for each (%)</span><Input class="h-8 w-20 text-right" type="number" step="0.01" placeholder="±0.00" bind:value={eachPlus}/></label>{/if}</div>{/if}</div>
  <div class="grid gap-px overflow-hidden rounded-lg border bg-border">
   <div class={['hidden gap-x-3 bg-muted px-3 py-1.5 text-xs text-muted-foreground sm:grid',columns]} aria-hidden="true"><span class="w-4"></span><span>Product</span><span class="text-right">Sample (g)</span>{#if anyKeeps}<span class="text-right">Stock + / − (%)</span>{/if}<span>Comes off</span></div>
   {#each lines as l,i (i)}{const on=$derived(ticked.includes(i))}{const wrong=$derived(on?problem(i):'')}
    <div class={['grid grid-cols-[auto_minmax(0,1fr)] items-start gap-x-3 gap-y-2 p-3 transition-colors sm:items-center',columns,on?'bg-primary/5':'bg-card']}>
     <Checkbox class="mt-0.5 sm:mt-0" aria-label={`Tick ${l.description}`} checked={on} onCheckedChange={v=>tick(i,v)}/>
     <div class="min-w-0"><div class="truncate font-medium" translate="no">{l.label||l.description}</div><div class="label tabular-nums">{grams(l.netWeightMg)}{l.touchBps?` · ${percent(l.touchBps)}`:''}</div>
      {#if l.tests?.length}<div class="mt-1 flex flex-wrap gap-1">{#each l.tests as t,n (t.id||n)}<span class={['inline-flex items-center gap-1 rounded-full py-0.5 pl-2 text-[11px] font-medium tabular-nums',t.done?'bg-emerald-500/15 pr-2 text-emerald-700':'bg-amber-500/15 pr-1 text-amber-800']}><span translate="no">{placeName(t.placeId)}</span>{grams(t.weightMg)}{#if t.done}<Check class="size-3"/>{:else}<button type="button" class="grid size-5 place-items-center rounded-full hover:bg-amber-500/25" aria-label={`Take back what ${placeName(t.placeId)} was given`} title="Not given after all" onclick={()=>takeBack(i,n)}><X class="size-3"/></button>{/if}</span>{/each}</div>{/if}
     </div>
     <div class="col-start-2 flex flex-wrap items-end gap-x-2 gap-y-2 sm:contents">
      <label class="grid gap-1"><span class="label sm:sr-only">Sample (g)</span><Input class="h-9 w-28 text-right sm:w-full" type="number" inputmode="decimal" min="0" step="0.001" aria-label={`Sample of ${l.description} in grams`} title="Weight of the sample in grams" placeholder={each?each.toFixed(3):'0.000'} value={own[i]?.weight} oninput={e=>{own[i]={...own[i],weight:number(e)};if(!on)tick(i,true)}}/></label>
      {#if keeps(l)}<label class="grid gap-1"><span class="label sm:sr-only">Stock + / − (%)</span><Input class="h-9 w-28 text-right sm:w-full" type="number" step="0.01" aria-label={`Points for stock of ${l.description}`} title="Added to the purity for stock, or taken off it with a minus: 50.50 with 0.50 is in stock at 51.00. Blank: the same purity" placeholder={eachPlus?points(Math.round(eachPlus*100)):'±0.00'} value={own[i]?.plus} oninput={e=>{own[i]={...own[i],plus:number(e)};if(!on)tick(i,true)}}/></label>{:else if anyKeeps}<span class="hidden sm:block"></span>{/if}
      <ToggleGroup.Root type="single" variant="outline" size="sm" aria-label={`Sample of ${l.description} comes off`} value={beforeOf(i)?'before':'after'} onValueChange={v=>{if(v){own[i]={...own[i],before:v==='before'};if(!on)tick(i,true)}}}><ToggleGroup.Item value="after" title="After Remove: only stock is less">After</ToggleGroup.Item><ToggleGroup.Item value="before" title="Before Remove: invoice and stock are less">Before</ToggleGroup.Item></ToggleGroup.Root>
     </div>
     {#if on}<p class={['col-start-2 text-xs tabular-nums sm:col-end-[-1]',wrong?'text-destructive':'text-muted-foreground']}>{#if wrong}{wrong}{:else}{const a=$derived(after(i))}{const plus=$derived(plusOf(i))}<span>Invoice</span> {grams(a.net)} · <span>{out?'Stock less':'Stock more'}</span> {grams(a.stock)}{#if plus}{' · '}<span>{l.touchBps?'In stock at':'In stock at the purity'}</span> {l.touchBps?percent(l.touchBps+plus):points(plus)}{/if}{#if onlyOf(l)}{' · '}<span>The invoice stays at</span> {percent(l.touchBps)}{/if}{/if}</p>{/if}
    </div>
   {/each}
  </div>
  {#if anyKeeps}<p class="label">Stock + / − is added to the purity for stock, or taken off it with a minus: 50.50 with 0.50 is kept in stock at 51.00. Blank keeps the same purity.</p>{/if}
 </section>
 <TouchSlip bind:given bind:note bind:photos bind:uploading bind:error {store}/>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 <Dialog.Footer class="items-center"><Button type="button" variant="ghost" onclick={()=>open=false}>Done</Button><Button type="button" disabled={!ready} onclick={send}><FlaskConical data-icon="inline-start"/>{ticked.length?`Give ${many(ticked.length,'product')}`:'Give'}</Button></Dialog.Footer>
</Dialog.Content></Dialog.Root>
