<script lang="ts">
 import { untrack } from 'svelte';
 import { Plus, Send, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import Combobox from './Combobox.svelte';
 import { sendReorder, type ReorderItem, type ReorderSent } from '$lib/ai';
 import { lowPlace, suggestOrder, type LowRow } from '$lib/lowstock';
 import { grams, percent, shownUnit, toUnit, fromUnit, unitStep, rangeLabel, hasFeature, type ERPRecord, type Metal } from '$lib/types';
 // An order from the Low stock tab: the ticked rows as the lines of one purchase order to the party chosen, a vendor or any customer.
 // Each line has the name the party knows the product by (blank: its own), the required weight, a comment for them and, for gold,
 // silver and every metal with touch, the touch range asked for: the row's range group's, else the touch AnnexOne AI suggests
 // ("to" blank: that touch exactly). All of it is printed on the order and its slip. The party starts as the one AI picks for most
 // lines (who they are usually ordered from). Each line remembers the rows it was ordered for, so only those show Ordered.
 // Add a line puts any other product of this metal on the order too, starting at its most stocked touch; it is ordered for no low row.
 // With a due date, Remind keeps a reminder of it in Annex Reminder until the order is completed, invoiced or cancelled.
 // done: the order made, so the tab can offer its slip.
 let {open=$bindable(),rows,items,records,metal,imitation,done}: {open:boolean;rows:LowRow[];items:Map<string,ReorderItem>;records:ERPRecord[];metal:Metal;imitation:boolean;done:(sent:ReorderSent[])=>void}=$props();
 type Num = number|null|undefined;
 // Weights are typed in the metal's unit (Settings → Metals), g or kg.
 const wUnit=shownUnit();
 type Draft = { key: string; productId: string; name: string; code: string; hint: string; places: string[]; label: string; note: string; from: Num; to: Num; weight: Num; pieces: Num };
 // The lines, one a product and touch range: two rows of one product asking the same range (a group and a group inside it) make
 // one line of the bigger weight, ordered for both rows.
 const start=untrack(()=>{const out:Draft[]=[];const votes=new Map<string,number>();
  for(const r of rows){const item=items.get(r.product.id);const s=suggestOrder(r,item,records,imitation);if(s.vendorId)votes.set(s.vendorId,(votes.get(s.vendorId)??0)+1);
   const key=`${r.product.id}:${s.fromBps}:${s.toBps}`;const at=out.find(x=>x.key===key);
   if(at){at.weight=Math.max(Number(at.weight)||0,toUnit(s.weightMg,wUnit));if(!at.places.includes(lowPlace(r.view)))at.places.push(lowPlace(r.view));at.hint+=` · also ${r.view?.path??'own minimum'}`;continue}
   const hint=[r.view?`${r.view.path}${r.range?` · ${rangeLabel(r.range)}`:''}`:'Own minimum',`short ${grams(s.shortMg)}`,s.aiMg?`AI ${grams(s.aiMg)}${item?.qtyBasis==='usual'?' (usual order)':''}`:'',s.toBps&&s.touchBps?`mostly ${percent(s.touchBps)}`:'',r.ordered.length?`${grams(r.orderedMg)} on order`:''].filter(Boolean).join(' · ');
   out.push({key,productId:r.product.id,name:r.product.name,code:r.product.code,hint,places:[lowPlace(r.view)],label:'',note:'',from:s.fromBps?s.fromBps/100:undefined,to:s.toBps?s.toBps/100:undefined,weight:toUnit(s.weightMg,wUnit),pieces:undefined})}
  return {lines:out,vendor:[...votes].sort((a,b)=>b[1]-a[1])[0]?.[0]??''}});
 let lines=$state(start.lines);
 let vendorId=$state(start.vendor);
 let dueDate=$state('');let remind=$state(true);let notes=$state('Low stock order');let busy=$state(false);let error=$state('');
 let canRemind=hasFeature('reminders');
 let parties=$derived(records.filter(r=>r.kind==='customers').map(c=>({value:c.id,label:c.name,hint:[c.businessName,c.phones[0],c.city].filter(Boolean).join(' · '),text:`${c.name} ${c.businessName} ${c.phones.join(' ')} ${c.city} ${c.code}`,exact:[c.code]})));
 // Who AnnexOne AI suggests, for how many of these lines: the party it is usually ordered from, else the best margin.
 let suggested=$derived.by(()=>{const by=new Map<string,{name:string;n:number;orders:number}>();for(const r of rows){const v=items.get(r.product.id)?.vendor;if(!v)continue;const x=by.get(v.id)??{name:v.name,n:0,orders:0};x.n++;x.orders=Math.max(x.orders,v.orders);by.set(v.id,x)}return [...by].sort((a,b)=>b[1].n-a[1].n)});
 const filled=(n:Num)=>n!=null&&String(n)!=='';
 // Any product of this metal, to add as a line of its own.
 let products=$derived(records.filter(p=>p.kind==='products'&&p.metal===metal));
 let productOptions=$derived(products.map(p=>({value:p.id,label:p.name,hint:[p.code,p.category,p.group].filter(Boolean).join(' · '),text:`${p.name} ${p.code} ${p.category} ${p.group}`,exact:[p.code]})));
 let addId=$state('');let added=0;
 function addLine(id:string){
  const p=products.find(x=>x.id===id);if(!p)return;
  const most=[...(p.stocks??[])].sort((a,b)=>b.weightMg-a.weightMg)[0];
  lines=[...lines,{key:`${p.id}:added:${++added}`,productId:p.id,name:p.name,code:p.code,hint:'Added by hand',places:[],label:'',note:'',from:!imitation&&most?.touchBps?most.touchBps/100:undefined,to:undefined,weight:undefined,pieces:undefined}];
  queueMicrotask(()=>addId='');
 }
 async function submit(e:SubmitEvent){
  e.preventDefault();error='';
  if(!vendorId){error='Choose who the order goes to.';return}
  if(!lines.length){error='Keep at least one line.';return}
  for(const l of lines){
   if(!(Number(l.weight)>0)&&!(imitation&&Number(l.pieces)>0)){error=`Enter the required weight of ${l.name}.`;return}
   if(!imitation&&!(Number(l.from)>0&&Number(l.from)<=100)){error=`Enter a purity from 0.01–100% for ${l.name}.`;return}
   if(!imitation&&filled(l.to)&&!(Number(l.to)>=Number(l.from)&&Number(l.to)<=100)){error=`The purity range of ${l.name} runs from low to high, up to 100%; leave "to" blank for one purity.`;return}
  }
  busy=true;
  try{const reply=await sendReorder(metal,[{vendorId,dueDate:dueDate||undefined,remind:canRemind&&remind&&!!dueDate,notes:notes.trim(),lines:lines.map(l=>({productId:l.productId,touchBps:imitation?0:Math.round(Number(l.from)*100),touchToBps:!imitation&&filled(l.to)?Math.round(Number(l.to)*100):undefined,weightMg:fromUnit(Number(l.weight)||0,wUnit),pieces:filled(l.pieces)?Math.round(Number(l.pieces)):undefined,label:l.label.trim()||undefined,note:l.note.trim()||undefined,lowFor:l.places}))}]);
   toast.success(reply.message);done(reply.data);open=false}
  catch(err){error=(err as Error).message}finally{busy=false}
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl"><Dialog.Header><Dialog.Title>Order {lines.length} low stock line{lines.length===1?'':'s'}</Dialog.Title><Dialog.Description>One purchase order to a vendor or a customer. Each line has the name your vendor knows it by, the required weight, a comment for them{imitation?'':' and the purity range, from its range group'}; all of it is printed on the order slip. Lines start as AnnexOne AI suggests; change any of them.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={submit}>
  <div class="grid gap-3 sm:grid-cols-[2fr_1fr]">
   <div class="field"><span class="label">Order to (vendor or customer)</span><Combobox options={parties} bind:value={vendorId} label="Order to" placeholder="Search name, phone or city…"/>
    {#if suggested.length}<span class="label">AI suggests {#each suggested.slice(0,3) as [id,s],i (id)}{i?', ':''}<Button variant="link" size="sm" class="h-auto p-0 text-current underline" onclick={()=>vendorId=id}>{s.name}</Button> for {s.n} line{s.n===1?'':'s'}{s.orders?` (ordered ${s.orders}×)`:''}{/each}</span>{/if}</div>
   <div class="field"><label class="field"><span class="label">Wanted by (optional)</span><Input type="date" bind:value={dueDate}/></label>
    {#if canRemind&&dueDate}<label class="flex items-center gap-2 text-sm"><Checkbox bind:checked={remind}/>Remind me on this date</label>{/if}</div>
  </div>
  <ul class="grid gap-2">{#each lines as l,i (l.key)}<li class="grid gap-2 rounded-md border p-3">
   <div class="flex flex-wrap items-start justify-between gap-2"><span class="min-w-0"><span class="block truncate font-medium">{l.name}{l.code?` · ${l.code}`:''}</span><span class="label">{l.hint}</span></span>
    <Button type="button" variant="ghost" size="icon-sm" aria-label={`Remove ${l.name}`} title="Remove this line" disabled={lines.length===1} onclick={()=>lines=lines.filter((_,k)=>k!==i)}><Trash2/></Button></div>
   <div class="grid gap-2 sm:grid-cols-4">
    <label class="field sm:col-span-2"><span class="label">Name for the vendor (blank: its own)</span><Input maxlength={120} placeholder={l.name} bind:value={l.label}/></label>
    <label class="field"><span class="label">Required weight ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} required={!imitation} bind:value={l.weight}/></label>
    {#if imitation}<label class="field"><span class="label">Pieces</span><Input type="number" min="0" step="1" bind:value={l.pieces}/></label>
    {:else}<div class="field"><span class="label">Purity range (%)</span><div class="flex items-center gap-1"><Input type="number" min="0.01" max="100" step="0.01" required aria-label={`${l.name}: purity from (%)`} placeholder="From" bind:value={l.from}/><span aria-hidden="true">–</span><Input type="number" min="0.01" max="100" step="0.01" aria-label={`${l.name}: purity to (%), blank for one purity`} placeholder="To" bind:value={l.to}/></div></div>{/if}
    <label class="field sm:col-span-4"><span class="label">Comment for the vendor</span><Input maxlength={300} placeholder="e.g. plain finish, 18 inch, hallmark" bind:value={l.note}/></label>
   </div>
  </li>{/each}</ul>
  <div class="field"><span class="label flex items-center gap-1.5"><Plus class="size-3.5"/>Add a line: another product of {metal}</span><Combobox options={productOptions} bind:value={addId} onchange={addLine} label="Add a product line" placeholder="Search a product by name or code…"/></div>
  <label class="field"><span class="label">Notes on the order</span><Textarea rows={2} maxlength={2000} bind:value={notes}/></label>
  {#if error}<p class="text-destructive">{error}</p>{/if}
  <p class="label">Each line repeats the vendor's last terms on that product (wastage, labour rate). A vendor on AnnexOne gets the order on its AES page; print the order slip for the others.</p>
  <Dialog.Footer><Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}><Send data-icon="inline-start"/>{busy?'Ordering…':`Make the order${lines.length?` (${lines.reduce((t,l)=>t+(Number(l.weight)||0),0).toLocaleString('en-IN',{maximumFractionDigits:3})} g)`:''}`}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
