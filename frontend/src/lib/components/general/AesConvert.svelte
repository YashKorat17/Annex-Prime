<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { ArrowLeft, ArrowRight, Check, TriangleAlert } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import Combobox from './Combobox.svelte';
 import { go } from '$lib/router.svelte';
 import { titleWords } from '$lib/validate';
 import { blankRecord, grams, interState, invoiceTypes, isImitation, lineTax, money, percent, plays, priceLine, rateSplit, type AesInvoice, type ERPRecord, type Line, type LineInput } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Converts an invoice another business sent on AES into one of this company's own, step by step, since the two keep their
 // own parties and products under their own names and IDs:
 //   1. bill type (the mirror of the seller's: their sale is your purchase) and your party for that business;
 //   2. your product for each of its lines, or none (the line is kept by name and no stock moves);
 //   3. the final figures as your books will work them out (your product's GST, your party's state), against the seller's.
 // Saving issues it as any invoice does (stock and the party's balance post), then marks the AES invoice added to your books.
 // It is the seller's own bill in your books, so it is never sent back to them (or anyone) on AES.
 let {store,bill,open=$bindable(false)}:{store:WorkspaceStore;bill:AesInvoice;open?:boolean}=$props();
 const mirror:Record<string,string>={sales:'purchase',retail:'purchase',purchase:'sales',sales_return:'purchase_return',purchase_return:'sales_return'};
 const types=['purchase','sales','purchase_return','sales_return'];
 let step=$state(1);let busy=$state(false);let error=$state('');
 // Where the steps start; the dialog is made anew for each bill (keyed by its ID), so these are read once.
 let type=$state(untrack(()=>mirror[bill.type||'sales']??'purchase'));
 let date=$state(untrack(()=>bill.date));
 // Your side of the bill: a purchase or a purchase return is with a vendor, a sale or a sales return with a customer.
 let role=$derived<'vendor'|'customer'>(type.startsWith('purchase')?'vendor':'customer');
 let customers=$derived(store.records.filter(r=>r.kind==='customers'&&!r.is_delete));
 const digits=(s='')=>s.replace(/\D/g,'').slice(-10);
 const same=(a='',b='')=>!!a&&a.trim().toLowerCase()===b.trim().toLowerCase();
 // The business as one of your parties. It is chosen for you only when you tied the two yourself: the party you confirmed for it
 // on AES, or the one an earlier bill of theirs went to. Its GSTIN, phone and name are what it typed about itself, so a party
 // that only shares those is offered (alike) and you choose it: a stranger's bill must not post to your real vendor by itself.
 const knownParty=()=>{const f=bill.from;const theirs=new Set(store.aes.filter(b=>b.from.id===f.id).map(b=>b.id));
  const before=store.records.find(r=>r.kind==='invoices'&&!r.is_delete&&r.aesFrom&&theirs.has(r.aesFrom))?.customerId;
  return customers.find(c=>!!f.id&&c.aesOk===f.id)??customers.find(c=>c.id===before)};
 let partyId=$state(untrack(()=>knownParty()?.id??''));
 let alike=$derived.by(()=>{const f=bill.from;const by=(what:string,c?:ERPRecord)=>c?{party:c,what}:undefined;
  return by('GSTIN',customers.find(c=>f.gstin&&same(c.gstin,f.gstin)))??by('phone number',customers.find(c=>digits(f.phone)&&c.phones.some(p=>digits(p)===digits(f.phone))))??by('name',customers.find(c=>same(c.name,f.name)||same(c.businessName,f.name)))});
 let party=$derived(customers.find(c=>c.id===partyId));
 let partyOptions=$derived(customers.filter(c=>c.id===partyId||plays(c,role)).map(c=>({value:c.id,label:c.name+(c.businessName?` · ${c.businessName}`:''),hint:[c.gstin,c.phones[0],c.code].filter(Boolean).join(' · '),text:`${c.name} ${c.businessName} ${c.phones.join(' ')} ${c.code} ${c.gstin} ${c.city}`,exact:[c.code,c.gstin].filter(Boolean)})));
 let metalKnown=$derived(store.settings.metals.some(m=>m.name===bill.metal));
 let imit=$derived(isImitation(store.settings,bill.metal));
 // A party for the business, from what its bill shows, when you do not have one yet.
 async function addParty(){busy=true;error='';try{const f=bill.from;
   const saved=(await store.create('customers',{...blankRecord('customers'),name:titleWords(f.name),gstin:f.gstin||'',email:f.email||'',phones:f.phone?[f.phone]:[],address:f.address||'',city:titleWords(f.city||''),state:titleWords(f.state||''),partyType:role,metals:[bill.metal]} as ERPRecord)).data;
   partyId=saved.id;toast.success(`${saved.name} added as a ${role}`)}catch(e){error=(e as Error).message}finally{busy=false}}

 // Step 2: your product for each line, matched by name where one is plainly the same; 'none' keeps the line by its name.
 const none='none';
 let products=$derived(store.records.filter(r=>r.kind==='products'&&!r.is_delete&&r.metal===bill.metal));
 const guessProduct=(l:Line)=>{const d=l.description.trim().toLowerCase();if(!d)return none;
  return (products.find(p=>p.name.toLowerCase()===d)??products.find(p=>p.code&&p.code.toLowerCase()===d)??products.find(p=>p.name.toLowerCase().includes(d)||d.includes(p.name.toLowerCase())))?.id??none};
 let picks=$state<string[]>(untrack(()=>bill.lines.map(guessProduct)));
 let productOptions=$derived([{value:none,label:'Not in my products',hint:'Kept by its name; no stock moves',text:'none not in my products no stock'},...products.map(p=>({value:p.id,label:p.name,hint:[p.code,p.category].filter(Boolean).join(' · '),text:`${p.name} ${p.code} ${p.category} ${p.hsn}`,exact:[p.code,p.qrCode].filter(Boolean)}))]);

 // A retail bill's lines are in rupees at the day's fine rate; a purchase takes them as With Tax lines at the same rupees a gram.
 let retail=$derived(bill.type==='retail');
 // A rate keeps its third decimal: cut to two, the purchase came to another amount than the bill.
 const perGram=(l:Line)=>{const r=rateSplit(l.netWeightMg>0?(l.amountPaise-(l.discountPaise??0))*10/l.netWeightMg:0);return {ratePaise:r.paise,...(r.milli?{rateMilli:r.milli}:{})}};
 const inputOf=(l:Line):LineInput=>retail
  ?{description:l.description,metal:bill.metal,touchBps:imit?0:l.touchBps,weightMg:l.weightMg,bags:l.bags??[],wastageBps:0,rateType:'qty',pieces:0,...perGram(l),stockTouchBps:0,fineRatePaise:0,hsn:l.hsn,taxBps:l.taxBps}
  :{description:l.description,metal:bill.metal,touchBps:imit?0:l.touchBps,weightMg:l.weightMg,bags:l.bags??[],wastageBps:imit?0:l.wastageBps,rateType:l.rateType==='retail'?'qty':l.rateType,pieces:l.pieces,ratePaise:l.ratePaise,...(l.rateMilli?{rateMilli:l.rateMilli}:{}),stockTouchBps:0,fineRatePaise:0,hsn:l.hsn,taxBps:l.taxBps};
 let noTax=$derived(!retail&&bill.noTax);
 // Step 3: the lines as your books work them out: your product's name, HSN and GST slab, and your party's state for IGST.
 let lines=$derived(bill.lines.map((l,i)=>{const p=products.find(x=>x.id===picks[i]);return priceLine(p??{name:l.description,metal:bill.metal,hsn:l.hsn,taxBps:l.taxBps},inputOf(l))}));
 let igst=$derived(!!party&&!noTax&&interState(store.company,party));
 let taxes=$derived(noTax?lines.map(()=>0):lines.map(l=>lineTax(l,igst)));
 let subtotal=$derived(lines.reduce((s,l)=>s+l.amountPaise,0));
 let total=$derived(subtotal+taxes.reduce((s,t)=>s+t,0));
 let fine=$derived(imit?0:lines.reduce((s,l)=>s+l.fineMg,0));
 let theirFine=$derived(imit?0:bill.lines.reduce((s,l)=>s+l.fineMg,0));
 let gap=$derived(total-bill.amountPaise);

 function next(){error='';
  if(step===1){if(!metalKnown){error=`Your company does not work in ${bill.metal} yet. Add it in Settings, Metal and weights, then convert.`;return}
   if(!party){error=`Choose your ${role} for ${bill.from.name}, or add them.`;return}if(!date){error='Choose the date.';return}}
  step++}
 async function convert(){busy=true;error='';try{
   // aesFrom: the seller's bill this is made from, so it never goes back to them on AES.
   const r:ERPRecord={...blankRecord('invoices'),aesFrom:bill.id,type,customerId:partyId,metal:bill.metal,date,dueDate:bill.dueDate&&bill.dueDate>=date?bill.dueDate:'',noTax,discountPaise:0,
    lines:lines.map((l,i)=>({...l,productId:picks[i]===none?'':picks[i],rackId:'',rackName:''})),notes:[`From ${bill.from.name}, their ${bill.code}, on Annex Ecosystem.`,bill.notes].filter(Boolean).join('\n')};
   const saved=(await store.create('invoices',r)).data;
   await store.loadAes().catch(()=>{}); // the server marked theirs as converted into this bill
   toast.success(`${saved.code} saved from ${bill.code}: stock and the party balance are posted, and it is marked added to your books.`);
   open=false;if(store.metal!==bill.metal)store.setMetal(bill.metal);go(`/invoices/${saved.id}`)}catch(e){error=(e as Error).message}finally{busy=false}}
 const titles=['Bill type and party','Your products','Final figures'];
</script>

<Dialog.Root bind:open>
 <Dialog.Content class="max-h-[90dvh] overflow-y-auto sm:max-w-3xl">
  <Dialog.Header>
   <Dialog.Title>Convert {bill.code} into your books</Dialog.Title>
   <Dialog.Description>Step {step} of 3 · {titles[step-1]} · from {bill.from.name}, {money(bill.amountPaise)}</Dialog.Description>
   <div class="mt-2 grid grid-cols-3 gap-1.5" aria-hidden="true">{#each [1,2,3] as s (s)}<span class={['h-1 rounded-full',s<=step?'bg-black':'bg-muted']}></span>{/each}</div>
  </Dialog.Header>

  {#if step===1}
   <div class="grid gap-4">
    <div class="grid gap-1.5">
     <span class="label">Bill type in your books. Their {(invoiceTypes[bill.type||'sales']||'sales').toLowerCase()} invoice is your {(invoiceTypes[mirror[bill.type||'sales']]||'').toLowerCase()}.</span>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={type} onValueChange={v=>{if(!v)return;type=v;error=''}} aria-label="Bill type">{#each types as t (t)}<ToggleGroup.Item value={t}>{invoiceTypes[t]}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    </div>
    <div class="grid gap-1.5">
     <span class="label">Your {role} for {bill.from.name}{bill.from.gstin?` (GSTIN ${bill.from.gstin})`:''}</span>
     <Combobox label={`Your ${role}`} placeholder="Search by name, phone, GSTIN or code" options={partyOptions} bind:value={partyId}/>
     {#if !party&&alike}<div class="flex flex-wrap items-center gap-2 rounded-md border border-amber-600/60 bg-amber-50 px-3 py-2 text-sm text-amber-900"><span class="min-w-0 flex-1"><span translate="no">{alike.party.name}</span> has the same {alike.what}. The sender typed it themselves, so choose this party only if you know the bill is theirs.</span><Button type="button" size="sm" variant="outline" onclick={()=>partyId=alike!.party.id}>Use this party</Button></div>{/if}
     {#if !party}<div class="flex flex-wrap items-center gap-2"><span class="label">Not in your {role}s?</span><Button type="button" size="sm" variant="outline" disabled={busy} onclick={addParty}>Add {bill.from.name} as a {role}</Button></div>
     {:else}<p class="label">{party.name}{party.gstin?` · ${party.gstin}`:''}{party.phones[0]?` · ${party.phones[0]}`:''}</p>{/if}
    </div>
    <label class="grid max-w-48 gap-1.5"><span class="label">Date</span><Input type="date" bind:value={date}/></label>
    {#if !metalKnown}<p class="flex items-start gap-1.5 text-destructive"><TriangleAlert class="mt-0.5 size-4 shrink-0"/>This bill is in {bill.metal}, which your company does not work in yet. Add it in Settings, Metal and weights.</p>{/if}
   </div>
  {:else if step===2}
   <div class="grid gap-3">
    <p class="label">Each business names its products its own way. Pick your product for each line: its stock moves when the bill is saved. Not in my products keeps the line by its name and moves no stock.</p>
    {#each bill.lines as l,i (i)}<div class="grid gap-2 rounded-md border p-3 sm:grid-cols-[1fr_1.2fr] sm:items-center">
     <div class="min-w-0"><div class="font-medium break-words">{i+1}. {l.description||'Line'}</div><div class="label tabular-nums">{grams(l.netWeightMg)}{imit?(l.pieces?` · ${l.pieces} pcs`:''):` · ${percent(l.touchBps)}${l.wastageBps?` + ${percent(l.wastageBps)}`:''}`} · {money(l.amountPaise)}</div></div>
     <Combobox label={`Your product for line ${i+1}`} placeholder="Search your products" options={productOptions} bind:value={picks[i]}/>
    </div>{/each}
    {#if !products.length}<p class="label">You have no {bill.metal.toLowerCase()} products yet: every line is kept by its name, and no stock moves.</p>{/if}
   </div>
  {:else}
   <div class="grid gap-3">
    <p class="label">{invoiceTypes[type]} invoice to {party?.name} on {date}, worked out as your books do: your products' GST slabs and {igst?'IGST (another state)':'CGST and SGST (your state)'}.</p>
    <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Product</th><th class="num">Net</th>{#if !imit}<th class="num">Fine</th>{/if}<th class="num">Amount</th><th class="num">GST</th></tr></thead><tbody>
     {#each lines as l,i (i)}<tr><td><div class="font-medium">{l.description}</div><div class="label">{picks[i]===none?'Not in my products: no stock moves':l.hsn?`HSN ${l.hsn}`:''}</div></td><td class="num">{grams(l.netWeightMg)}{l.pieces?` · ${l.pieces} pcs`:''}</td>{#if !imit}<td class="num">{grams(l.fineMg)}</td>{/if}<td class="num">{money(l.amountPaise)}</td><td class="num">{noTax?'—':`${money(taxes[i])}`}<div class="label">{noTax?'':percent(l.taxBps)}</div></td></tr>{/each}
    </tbody></Table.Root></div>
    <dl class="ml-auto grid w-full max-w-sm gap-1 tabular-nums">
     <div class="flex justify-between"><dt>Subtotal</dt><dd>{money(subtotal)}</dd></div>
     <div class="flex justify-between"><dt>Tax</dt><dd>{noTax?'Without tax':money(total-subtotal)}</dd></div>
     {#if !imit}<div class="flex justify-between"><dt>Fine</dt><dd>{grams(fine)}</dd></div>{/if}
     <div class="flex justify-between border-t pt-1 font-semibold"><dt>Your total</dt><dd>{money(total)}</dd></div>
     <div class="label flex justify-between"><dt>{bill.from.name}'s total</dt><dd>{money(bill.amountPaise)}</dd></div>
    </dl>
    {#if gap!==0||fine!==theirFine}<p class="flex items-start gap-1.5 rounded-md border border-amber-600/60 bg-amber-50 px-3 py-2 text-sm text-amber-900"><TriangleAlert class="mt-0.5 size-4 shrink-0"/><span>{gap!==0?`Your total is ${money(Math.abs(gap))} ${gap>0?'more':'less'} than theirs`:''}{gap!==0&&fine!==theirFine?', and ':''}{fine!==theirFine?`the fine differs by ${grams(Math.abs(fine-theirFine))}`:''}: your products' GST slabs{retail?', the retail lines taken in rupees a gram':''} or your party's state differ from theirs. Check before converting.</span></p>
    {:else}<p class="flex items-center gap-1.5 text-sm"><Check class="size-4"/>Matches {bill.from.name}'s bill.</p>{/if}
   </div>
  {/if}

  {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
  <div class="flex flex-wrap justify-between gap-2 border-t pt-4">
   {#if step>1}<Button type="button" variant="outline" disabled={busy} onclick={()=>{step--;error=''}}><ArrowLeft data-icon="inline-start"/>Back</Button>{:else}<span></span>{/if}
   {#if step<3}<Button type="button" disabled={busy} onclick={next}>Next<ArrowRight data-icon="inline-end"/></Button>
   {:else}<Button type="button" disabled={busy} onclick={convert}>{busy?'Converting…':'Convert and save'}<Check data-icon="inline-end"/></Button>{/if}
  </div>
 </Dialog.Content>
</Dialog.Root>
