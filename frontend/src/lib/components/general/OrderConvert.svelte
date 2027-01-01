<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowLeft, ArrowRight, Check, TriangleAlert } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import RateInput from './RateInput.svelte';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import Combobox from './Combobox.svelte';
 import RackPicker from './RackPicker.svelte';
 import LineTable from './LineTable.svelte';
 import BalanceChange from './BalanceChange.svelte';
 import StockShortages from './StockShortages.svelte';
 import { BillLists } from '$lib/billlists.svelte';
 import { go } from '$lib/router.svelte';
 import { stockShortages } from '$lib/stockcheck';
 import { patterns } from '$lib/validate';
 import { amountOf, fineOf, fromUnit, grams, inMetal, interState, invoiceSign, invoiceTypes, isImitation, lineTax, money, owed, owedTone, piecesOf, plays, priceLine, qtyLabel, rateFromUnit, rateRupees, rateSplit, rateToUnit, settingsOf, stockTotal, today, toUnit, touchAsked, unitOf, unitStep, unitWeight, type Bag, type ERPRecord, type Line, type LineInput, type WeightUnit } from '$lib/types';
 import { gstOf, taxFree as isTaxFree } from '$lib/industry';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Convert to invoice on an order still open (open, in progress or ready), step by step, as AES's Convert into my books does:
 //   1. bill type (a purchase order is a purchase, any other order a sale) and the party, with their balance and fine now;
 //   2. your product for each of the order's lines and what is delivered: weight, touch, wastage, rate, pieces and rack.
 //      A line can be left out; Not in my products keeps it by its name and moves no stock;
 //   3. the rest of the bill (due date, without tax, notes) and its final figures, the party's balance after it and any stock
 //      that is short, which can be filled from there.
 // Saving issues it as any invoice does (stock and the party balance post) through the order's convert (stats/src/records_ext.rs,
 // convert_order_to_invoice): all lines complete the order; some lines take only those off it and the rest stay on the order.
 let {store,order,open=$bindable(false)}:{store:WorkspaceStore;order:ERPRecord;open?:boolean}=$props();
 const types=['sales','purchase'];
 let step=$state(1);let busy=$state(false);let error=$state('');
 // The dialog is made anew for each order (keyed by its ID), so these are read once.
 const metal=untrack(()=>order.metal);
 const settings=untrack(()=>settingsOf(store.company));
 const imit=isImitation(settings,metal);
 const wUnit=unitOf(settings,metal);
 // Step 1. The bill is made today, as a quote's or an order's dates are not a bill's.
 let type=$state(untrack(()=>order.type==='purchase'?'purchase':'sales'));
 // The parties, products and racks the steps choose from (BillLists): a short list whole, and from a long one what the order names and
 // what is searched for, so a big business does not download three lists for one order. The dialog opens at once, and the steps show
 // when what the order names is here (load).
 const lists=untrack(()=>new BillLists(store,metal));
 // A request that fails here is left alone: what it was for is asked for again when it is used, and that says what is wrong.
 const quietly=(p:Promise<unknown>)=>void p.catch(()=>{/* asked for again when it is used */});
 let date=$state(today());
 let role=$derived<'vendor'|'customer'>(type==='purchase'?'vendor':'customer');
 let customers=$derived(lists.customers.filter(r=>!r.is_delete&&(inMetal(r,metal)||r.id===order.customerId)));
 let partyId=$state(untrack(()=>order.customerId));
 let party=$derived(customers.find(c=>c.id===partyId));
 const partySearch=(q:string)=>lists.find('customers',q,c=>plays(c,role));
 $effect(()=>{const side=role;untrack(()=>quietly(lists.begin('customers',c=>plays(c,side))))});
 let partyOptions=$derived(customers.filter(c=>c.id===partyId||plays(c,role)).map(c=>({value:c.id,label:c.name+(c.businessName?` · ${c.businessName}`:''),hint:[c.phones[0],c.code,owed(amountOf(c,metal),money),!imit&&`${owed(fineOf(c,metal),grams)} fine`].filter(Boolean).join(' · '),text:`${c.name} ${c.businessName} ${c.phones.join(' ')} ${c.code} ${c.gstin} ${c.city}`,exact:[c.code,c.gstin].filter(Boolean)})));

 // Step 2: one row per order line, in the inputs' units (the metal's unit, percent, rupees); none keeps the line by its name.
 const none='none';
 type Row={keep:boolean;productId:string;description:string;rateType:'weight'|'piece'|'qty';weight?:number;touch?:number;wastage?:number;rate?:number;pieces?:number;rackId:string;hsn:string;gst?:number;stockTouchBps:number;touchWas:number;bags:Bag[]};
 // With Tax lines (qty) are priced by the gram; weight and piece lines are weighed in the metal's unit.
 const unitFor=(rateType:string):WeightUnit=>rateType==='qty'?'g':wUnit;
 let products=$derived(lists.products.filter(r=>!r.is_delete&&r.metal===metal));
 let racks=$derived(lists.racks.filter(r=>!r.is_delete&&r.metal===metal));
 const rowOf=(l:Line):Row=>{const rateType=l.rateType==='qty'?'qty':l.rateType==='piece'?'piece':'weight';
  return {keep:true,productId:l.productId&&products.some(p=>p.id===l.productId)?l.productId:none,description:l.description,rateType,weight:toUnit(l.weightMg,unitFor(rateType))||undefined,touch:imit?undefined:l.touchBps/100,wastage:imit||rateType==='qty'?undefined:l.wastageBps/100,
   rate:l.ratePaise||l.rateMilli?(rateType==='weight'?rateToUnit(l.ratePaise,wUnit):rateRupees(l.ratePaise,l.rateMilli)):undefined,pieces:l.pieces||undefined,rackId:l.rackId||'',hsn:l.hsn||'',gst:l.taxBps/100,stockTouchBps:l.stockTouchBps??0,touchWas:l.touchBps,bags:l.bags??[]}};
 let rows=$state<Row[]>([]);let loaded=$state(false);let loadError=$state('');
 async function load(){loadError='';
  try{await Promise.all([lists.fetch('customers',[order.customerId]),lists.stock(order.lines.map(l=>l.productId))]);rows=order.lines.map(rowOf);loaded=true}
  catch(e){loadError=(e as Error).message}}
 untrack(()=>void load());
 // A party chosen here: its balance in memory from an earlier page may be old by now.
 $effect(()=>{const id=partyId;if(id)untrack(()=>quietly(lists.fetch('customers',[id])))});
 // A product picked for a line comes with the racks that hold it.
 const place=(id:string)=>{if(id&&id!==none)quietly(lists.stock([id]))};
 $effect(()=>{if(step===2&&lists.waiting('products'))untrack(()=>quietly(lists.begin('products')))});
 // The store keeps whole lists current by itself. What was read of a long one follows after each of its catch-ups: stock added here to a
 // line that was short, or a change made elsewhere.
 let caughtUp=untrack(()=>store.refreshed);
 $effect(()=>{const n=store.refreshed;if(n===caughtUp)return;caughtUp=n;untrack(()=>quietly(lists.again()))});
 // The row a stock shortfall's Edit line opened.
 let marked=$state(-1);
 const option=(p:ERPRecord)=>({value:p.id,label:p.name,hint:[p.code,p.category,`${qtyLabel(stockTotal(p),piecesOf(p.stocks))} in stock`].filter(Boolean).join(' · '),text:`${p.name} ${p.code} ${p.qrCode} ${p.category} ${p.hsn}`,exact:[p.code,p.qrCode].filter(Boolean)});
 let productOptions=$derived([{value:none,label:'Not in my products',hint:'Kept by its name; no stock moves',text:'none not in my products no stock'},...products.map(option)]);
 // Product pickers also ask the API's vector search, so misspelt names still find products.
 const productSearch=(q:string)=>lists.find('products',q);
 const productOf=(r:Row)=>r.productId===none?undefined:products.find(p=>p.id===r.productId);
 // A changed touch moves stock at that touch; the order's own stock touch stays only while its touch does.
 const inputOf=(r:Row):LineInput=>{const qty=r.rateType==='qty',touchBps=imit?0:Math.round((r.touch||0)*100),typed=rateSplit(r.rateType==='weight'?0:r.rate);
  return {description:r.description,metal,rackId:r.rackId,rackName:racks.find(x=>x.id===r.rackId)?.name??'',touchBps,weightMg:fromUnit(r.weight,unitFor(r.rateType)),bags:qty?[]:r.bags,wastageBps:imit||qty?0:Math.round((r.wastage||0)*100),
   rateType:r.rateType,pieces:qty&&!imit?0:Math.round(r.pieces||0),ratePaise:r.rateType==='weight'?rateFromUnit(r.rate,wUnit):typed.paise,...(typed.milli?{rateMilli:typed.milli}:{}),stockTouchBps:qty||touchBps!==r.touchWas?0:r.stockTouchBps,fineRatePaise:0,hsn:r.hsn.trim(),taxBps:Math.round((r.gst||0)*100)}};
 let priced=$derived(rows.map(r=>r.keep?priceLine(productOf(r)??{name:r.description,metal,hsn:r.hsn,taxBps:Math.round((r.gst||0)*100)},inputOf(r)):undefined));
 let kept=$derived(rows.map((r,i)=>r.keep?i:-1).filter(i=>i>=0));
 let lines=$derived(priced.filter((l):l is Line=>!!l));

 // Step 3: the rest of the bill and its figures, as the API works them out.
 let dueDate=$state('');let notes=$state(untrack(()=>order.notes??''));let noTax=$state(false);
 // A without-tax bill cannot hold With Tax lines; if the business is GST-free on sales, sales bills stay without tax.
 let anyQty=$derived(lines.some(l=>l.rateType==='qty'));
 let gstFree=$derived(isTaxFree(gstOf(store.company))&&type==='sales');
 $effect(()=>{if(gstFree&&!anyQty&&!noTax)noTax=true});
 let taxFree=$derived((noTax||gstFree)&&!anyQty);
 let igst=$derived(!!party&&!taxFree&&interState(store.company,party));
 let taxes=$derived(taxFree?lines.map(()=>0):lines.map(l=>lineTax(l,igst)));
 let subtotal=$derived(lines.reduce((s,l)=>s+l.amountPaise,0));
 let total=$derived(subtotal+taxes.reduce((s,t)=>s+t,0));
 let fine=$derived(imit?0:lines.reduce((s,l)=>s+l.fineMg,0));
 let sign=$derived(invoiceSign[type]??1);
 let style=$derived<'full'|'tax'>(lines.length&&lines.every(l=>l.rateType==='qty')?'tax':'full');
 // A sale takes stock out: what is short warns here and can be filled, as on the invoice form when it is issued.
 let shortages=$derived(step===3?stockShortages(lines,[...lists.products,...lists.racks],type,imit):[]);
 const shortError='Not enough stock to issue this bill. Fill it below, or go back and change those lines.';
 $effect(()=>{if(!shortages.length&&untrack(()=>error)===shortError)error=''});

 // Each kept line as the invoice form checks it before it adds it.
 function checkLines(){
  if(!kept.length)return 'Keep at least one line to invoice.';
  for(const i of kept){const r=rows[i],l=priced[i]!,n=`Line ${i+1}`;
   if(r.productId===none&&!r.description.trim())return `${n}: choose your product.`;
   if(imit?l.weightMg<0||l.weightMg+l.pieces<1:l.weightMg<1)return `${n}: enter a ${r.rateType==='qty'?'quantity':'weight'}${imit?' or pieces':''}.`;
   if(!imit&&(l.touchBps<1||l.touchBps>10000))return `${n}: enter a purity of 0.01–100%.`;
   if(l.wastageBps<0||l.wastageBps>10000||l.ratePaise<0)return `${n}: wastage and rate cannot be negative.`;
   if(r.rateType==='piece'&&l.pieces<1)return `${n}: enter the number of pieces for a per-piece rate.`;
   if(r.rateType==='qty'&&(l.ratePaise<1||l.taxBps<0||l.taxBps>10000||!new RegExp(`^(?:${patterns.hsn})?$`).test(l.hsn)))return `${n}: enter a rate, an HSN code of 4–8 digits and a GST of 0–100%.`;
   if(imit?l.netWeightMg<0||(!l.netWeightMg&&l.pieces<1):l.netWeightMg<1)return `${n}: net weight must be more than zero; check the weight against its bags.`}
  return ''}
 async function next(){error='';
  if(step===1){if(!party){error=`Choose the ${role} to invoice.`;return}if(!date){error='Choose the date.';return}}
  if(step===2){const e=checkLines();if(e){error=e;return}marked=-1;
   // Step 3 says what is short, so every product kept is here with its racks by then.
   busy=true;try{await lists.stock(kept.map(i=>rows[i].productId).filter(id=>id!==none))}catch(err){error=(err as Error).message;return}finally{busy=false}}
  step++}
 function editLine(line:number){marked=kept[line]??-1;error='';step=2}
 async function save(){error='';
  const e=checkLines();if(e){error=e;step=2;return}
  if(dueDate&&dueDate<date){error='The due date cannot be before the bill date.';return}
  if(shortages.length){error=shortError;return}
  busy=true;try{
   const partial=rows.some(x=>!x.keep);
   // The order's convert (Rust API) makes the invoice and takes the invoiced lines off the order in one step; the lines
   // not kept stay on the order, repriced, and the order stays open until its last line is invoiced.
   const reply=await store.action(order,'convert',{type,customerId:partyId,date,dueDate,noTax:taxFree,notes:notes.trim(),lines:$state.snapshot(lines),orderLines:partial?kept:order.lines.map((_,i)=>i)});
   const saved=reply.data as ERPRecord;
   toast.success(reply.message||`${saved.code} saved from ${order.code}.`);
   open=false;if(store.metal!==metal)store.setMetal(metal);go(`/invoices/${saved.id}`)}catch(err){error=(err as Error).message}finally{busy=false}}
 const titles=['Customer and bill type','Products','Details and save'];
</script>

<Dialog.Root bind:open>
 <Dialog.Content class="max-h-[90dvh] overflow-y-auto sm:max-w-4xl">
  <Dialog.Header>
   <Dialog.Title>Convert {order.code} to an invoice</Dialog.Title>
   <Dialog.Description>Step {step} of 3 · {titles[step-1]} · {order.lines.length} line{order.lines.length===1?'':'s'} · {metal}</Dialog.Description>
   <div class="mt-2 grid grid-cols-3 gap-1.5" aria-hidden="true">{#each [1,2,3] as s (s)}<span class={['h-1 rounded-full',s<=step?'bg-black':'bg-muted']}></span>{/each}</div>
  </Dialog.Header>

  {#if !loaded}
   <div class="grid justify-items-start gap-2 py-6">{#if loadError}<p class="text-destructive" role="alert">{loadError}</p><Button type="button" size="sm" variant="outline" onclick={load}>Try again</Button>{:else}<p class="label" role="status">Reading…</p>{/if}</div>
  {:else if step===1}
   <div class="grid gap-4">
    <div class="grid gap-1.5">
     <span class="label">Bill type. A sale takes stock out and the customer owes it; a purchase brings stock in and you owe the supplier.</span>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={type} onValueChange={v=>{if(!v)return;type=v;error=''}} aria-label="Bill type">{#each types as t (t)}<ToggleGroup.Item value={t}>{invoiceTypes[t]}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    </div>
    <div class="grid gap-1.5">
     <span class="label">{role==='vendor'?'Supplier':'Customer'}</span>
     <Combobox label={role==='vendor'?'Supplier':'Customer'} placeholder="Search by name, phone, GSTIN or code" options={partyOptions} search={partySearch} loading={lists.waiting('customers')} partial={!lists.whole('customers')} bind:value={partyId}/>
     {#if party}<div class="flex flex-wrap gap-x-4 gap-y-1 text-sm tabular-nums"><span class="label">{[party.gstin,party.phones[0],party.city].filter(Boolean).join(' · ')||party.code}</span><span>Balance <span class={['font-medium',owedTone(amountOf(party,metal))]}>{owed(amountOf(party,metal),money)}</span></span>{#if !imit}<span>Fine <span class={['font-medium',owedTone(fineOf(party,metal))]}>{owed(fineOf(party,metal),grams)}</span></span>{/if}</div>
     {:else if order.customerId&&!customers.some(c=>c.id===order.customerId)}<p class="label">The order's party is deleted: choose another.</p>{/if}
     {#if party&&!plays(party,role)}<p class="label">{party.name} is saved as a {role==='vendor'?'customer':'vendor'} only.</p>{/if}
    </div>
    <div class="grid gap-3 sm:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Date</span><Input type="date" bind:value={date}/></label>
     <div class="grid gap-1.5">
      <span class="label">Tax bill</span>
      <ToggleGroup.Root type="single" variant="outline" size="sm" value={String(taxFree)} onValueChange={v=>{if(v)noTax=v==='true'}} aria-label="Tax bill">
       <ToggleGroup.Item value="false" disabled={gstFree}>With tax</ToggleGroup.Item>
       <ToggleGroup.Item value="true" disabled={anyQty}>Without tax</ToggleGroup.Item>
      </ToggleGroup.Root>
     </div>
    </div>
   </div>
  {:else if step===2}
   <div class="grid gap-3">
    <p class="label">Pick your product for each line and fill in what is delivered. Its stock moves when the invoice is saved. Not in my products keeps the line by its name and moves no stock.</p>
    {#each rows as row,i (i)}{const l=$derived(order.lines[i])}{const p=$derived(priced[i])}{const u=$derived(unitFor(row.rateType))}{const stock=$derived(productOf(row)?.stocks??[])}
     <div class={['grid gap-3 rounded-md border p-3',!row.keep&&'bg-muted/50',marked===i&&'ring-2 ring-black']}>
      <div class="flex flex-wrap items-start justify-between gap-2">
       <div class="min-w-0"><div class="font-medium break-words">{i+1}. {l.label||l.description||'Line'}</div>
        <div class="label">Ordered {unitWeight(l.weightMg,unitFor(l.rateType))}{l.pieces?` · ${l.pieces} pcs`:''}{!imit&&l.touchBps?` · ${touchAsked(l)}`:''}{l.label&&l.description?` · ${l.description}`:''}{l.note?` · ${l.note}`:''}</div></div>
       <Button type="button" size="sm" variant="outline" onclick={()=>{row.keep=!row.keep;error=''}}>{row.keep?'Leave out':'Put back'}</Button>
      </div>
      {#if row.keep}
       <Combobox label={`Product for line ${i+1}`} placeholder="Search your products" options={productOptions} search={productSearch} loading={lists.waiting('products')} partial={!lists.whole('products')} bind:value={row.productId} onchange={place}/>
       <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
        <label class="field"><span class="label">{row.rateType==='qty'?'Qty (g)':`Weight (${u})`}</span><Input type="number" min="0" step={unitStep(u)} bind:value={row.weight}/></label>
        {#if !imit}<label class="field"><span class="label">{row.rateType==='qty'?'Stock purity (%)':'Purity (%)'}</span><Input type="number" min="0" max="100" step="0.01" list={`touches-${i}`} bind:value={row.touch}/>{#if stock.length}<datalist id={`touches-${i}`}>{#each stock as s (s.touchBps)}<option value={s.touchBps/100}>{grams(s.weightMg)} in stock</option>{/each}</datalist>{/if}</label>{/if}
        {#if row.rateType==='qty'}
         <RateInput label="Rate (₹)" min="0" bind:value={row.rate}/>
         <label class="field"><span class="label">HSN</span><Input inputmode="numeric" maxlength={8} bind:value={row.hsn}/></label>
         <label class="field"><span class="label">GST (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={row.gst}/></label>
        {:else}
         {#if !imit}<label class="field"><span class="label">Wastage (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={row.wastage}/></label>{/if}
         <label class="field"><span class="label">Rate by</span><NativeSelect class="w-full" bind:value={row.rateType}><option value="weight">Weight</option><option value="piece">Piece</option></NativeSelect></label>
         <RateInput label={row.rateType==='piece'?'Rate (₹ / piece)':'Labour (₹)'} unit={row.rateType==='piece'?null:wUnit} places={wUnit==='kg'?2:4} min="0" bind:value={row.rate}/>
         {#if imit||row.rateType==='piece'}<label class="field"><span class="label">Pieces</span><Input type="number" min="0" step="1" bind:value={row.pieces}/></label>{/if}
        {/if}
        {#if racks.length}<RackPicker label="Rack" choices={racks.map(x=>{const items=x.rackItems.filter(i=>i.productId===row.productId);return {r:x,held:items.reduce((t,i)=>t+i.weightMg,0),pieces:items.reduce((t,i)=>t+(i.pieces??0),0),has:items.some(i=>i.weightMg>0||(i.pieces??0)>0)}}).filter(x=>!row.productId||row.productId===none||type==='purchase'||type==='sales_return'||x.has||x.r.id===row.rackId).sort((a,b)=>Number(b.has)-Number(a.has))} bind:value={row.rackId}/>{/if}
       </div>
       {#if p}<div class="label tabular-nums">{row.bags.length?`Less ${row.bags.reduce((s,b)=>s+b.count,0)} bags · `:''}Net {unitWeight(p.netWeightMg,u)}{imit?(p.pieces?` · ${p.pieces} pcs`:''):p.fineMg?` · fine ${grams(p.fineMg)}`:''} · {money(p.amountPaise)}{row.productId===none?' · not in my products: no stock moves':''}</div>{/if}
      {/if}
     </div>
    {/each}
    {#if !products.length&&lists.whole('products')}<p class="label">You have no {metal.toLowerCase()} products yet: every line is kept by its name, and no stock moves.</p>{/if}
   </div>
  {:else}
   <div class="grid gap-4">
    <div class="grid gap-3 sm:grid-cols-[12rem_1fr]">
     <label class="field"><span class="label">Due date</span><Input type="date" min={date} bind:value={dueDate}/></label>
     <label class="field"><span class="label">Notes</span><Textarea rows={2} bind:value={notes}/></label>
    </div>
    {#if !anyQty&&!gstFree}<label class="flex items-center gap-2 text-sm"><Checkbox bind:checked={noTax}/>Without tax: no GST on any line</label>{/if}
    <p class="label">{invoiceTypes[type]} invoice to {party?.name} on {date}{taxFree?', without tax':`, ${igst?'IGST (another state)':'CGST and SGST (your state)'}`}.</p>
    <div class="-mx-2 overflow-x-auto"><LineTable {lines} {style} unit={wUnit} taxOf={(_,i)=>taxes[i]??0}/></div>
    <div class="grid gap-4 sm:grid-cols-2 sm:items-start">
     {#if party}<BalanceChange fine={!imit} entry="This bill" {metal} beforePaise={amountOf(party,metal)} afterPaise={amountOf(party,metal)+sign*total} beforeFineMg={fineOf(party,metal)} afterFineMg={fineOf(party,metal)+sign*fine}/>{:else}<span></span>{/if}
     <dl class="grid w-full gap-1 tabular-nums">
      <div class="flex justify-between"><dt>Subtotal</dt><dd>{money(subtotal)}</dd></div>
      <div class="flex justify-between"><dt>Tax</dt><dd>{taxFree?'Without tax':money(total-subtotal)}</dd></div>
      {#if !imit}<div class="flex justify-between"><dt>Fine</dt><dd>{grams(fine)}</dd></div>{/if}
      <div class="flex justify-between border-t pt-1 font-semibold"><dt>Total</dt><dd>{money(total)}</dd></div>
      {#if order.amountPaise&&order.amountPaise!==total}<div class="label flex justify-between"><dt>Order's amount</dt><dd>{money(order.amountPaise)}</dd></div>{/if}
     </dl>
    </div>
    {#if shortages.length}<StockShortages {shortages} unit={wUnit} imitation={imit} code={order.code} {store} onedit={editLine} current={()=>lists.current()}/>{/if}
    {#if rows.some(r=>!r.keep)}<p class="flex items-start gap-1.5 text-sm"><TriangleAlert class="mt-0.5 size-4 shrink-0"/>Left out: line{rows.filter(r=>!r.keep).length>1?'s':''} {rows.map((r,i)=>r.keep?0:i+1).filter(Boolean).join(', ')}. Only invoiced lines are removed; left-out products stay in {order.code}.</p>{/if}
   </div>
  {/if}

  {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
  <div class="flex flex-wrap justify-between gap-2 border-t pt-4">
   {#if step>1}<Button type="button" variant="outline" disabled={busy} onclick={()=>{step--;error=''}}><ArrowLeft data-icon="inline-start"/>Back</Button>{:else}<span></span>{/if}
   {#if step<3}<Button type="button" disabled={busy||!loaded} onclick={next}>Next<ArrowRight data-icon="inline-end"/></Button>
   {:else}<Button type="button" disabled={busy} onclick={save}>{busy?'Saving…':'Save invoice'}<Check data-icon="inline-end"/></Button>{/if}
  </div>
 </Dialog.Content>
</Dialog.Root>
