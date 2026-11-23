<script lang="ts" module>
 import { blankVariant, type RateUnit, type Variant } from './types';
 // Variants and prices, as a buyer picks them: the editor of a listing on the AnnexOne Shop and of a product's prices for links
 // and the shop (a product's Links & Shop). Inputs show percent, rupees and grams; a variant keeps hundredths of a percent, paise
 // and milligrams. A rate is for a gram, a kilogram or a piece; quantity prices give bigger orders their own wastage and rate.
 export type TierRow={min?:number;wastage?:number;rate?:number};
 // mode: how the variant is priced, which decides the fields it shows. By weight: a rate a gram or kilogram of fine (of weight with no touch),
 // times the piece's weight. Per piece: a rate a piece, whatever it weighs. Fixed: one price a piece, no rate. The listing keeps the same
 // fields as before (a fixed price is pricePaise, a piece rate is rateUnit 'pc'); the mode only says which of them count.
 export type Mode='weight'|'piece'|'fixed';
 export type Row={id:string;name:string;mode:Mode;touch?:number;wastage?:number;rate?:number;unit:RateUnit;weight?:number;price?:number;minQty?:number;inStock:boolean;tiers:TierRow[]};
 export const toRow=(v:Variant):Row=>({id:v.id,name:v.name,mode:v.pricePaise>0?'fixed':v.rateUnit==='pc'?'piece':'weight',touch:v.touchBps?v.touchBps/100:undefined,wastage:v.wastageBps?v.wastageBps/100:undefined,rate:v.ratePaise?v.ratePaise/100:undefined,unit:v.rateUnit==='kg'?'kg':v.rateUnit==='pc'?'pc':'g',weight:v.weightMg?v.weightMg/1000:undefined,price:v.pricePaise?v.pricePaise/100:undefined,minQty:v.minQty||undefined,inStock:v.inStock,
  tiers:(v.tiers??[]).map(t=>({min:t.minQty,wastage:t.wastageBps/100,rate:t.ratePaise?t.ratePaise/100:undefined}))});
 // What a buyer reads when the seller leaves the name blank: "92.5 touch · 10 g".
 export const suggest=(r:Row)=>[r.touch?`${r.touch} touch`:'',r.weight?`${r.weight} g`:''].filter(Boolean).join(' · ');
 export const toVariant=(r:Row):Variant=>{const fixed=r.mode==='fixed',piece=r.mode==='piece';return {...blankVariant(),id:r.id,name:r.name.trim()||suggest(r),touchBps:Math.round((r.touch||0)*100),wastageBps:r.mode==='weight'?Math.round((r.wastage||0)*100):0,
  ratePaise:fixed?0:Math.round((r.rate||0)*100),rateUnit:(fixed?'':piece?'pc':r.unit==='kg'?'kg':'g') as RateUnit,weightMg:Math.round((r.weight||0)*1000),pricePaise:fixed?Math.round((r.price||0)*100):0,minQty:Math.round(r.minQty||0),inStock:r.inStock,
  tiers:fixed?[]:r.tiers.filter(t=>t.min).map(t=>({minQty:Math.round(t.min||0),wastageBps:piece?0:Math.round((t.wastage||0)*100),ratePaise:Math.round((t.rate||0)*100)}))}};
</script>
<script lang="ts">
 import { Copy, Layers, Package, Plus, Scale, Tag, Trash2, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { money } from './format';
 import { at, unitLabel, unitPaise } from './types';
 // note: what the heading says under it; min: the fewest variants kept (a listing needs one, a product may have none).
 let {rows=$bindable(),note='One for each touch, weight or design a buyer can pick. Each has its own price.',min=1}:{rows:Row[];note?:string;min?:number}=$props();
 const modes:[Mode,string,string,typeof Scale][]=[['weight','By weight','Rate of fine × weight',Scale],['piece','Per piece','One rate a piece',Package],['fixed','Fixed price','Set price a piece',Tag]];
 function setMode(r:Row,m:Mode){r.mode=m;if(m==='piece')r.unit='pc';else if(r.unit==='pc')r.unit='g'}
 // A new quantity price starts from the variant's own wastage, at double the last quantity.
 const addTier=(r:Row)=>{const last=r.tiers.at(-1)?.min??Math.max(1,r.minQty||1);r.tiers.push({min:Math.max(2,last*2),wastage:r.wastage,rate:undefined})};
 // Another weight or touch of the same design starts as a copy.
 const duplicate=(i:number)=>{const r=rows[i];rows.splice(i+1,0,{...r,id:'',name:'',tiers:r.tiers.map(t=>({...t}))})};
 const num=(n:number,max=3)=>n.toLocaleString('en-IN',{maximumFractionDigits:max});
 // How the price was worked out, in the buyer's terms: "10 g × (92.5% + 8%) = 10.05 g fine × ₹7,500 / g".
 function workings(r:Row):string{const v=toVariant(r);
  if(r.mode==='fixed')return v.pricePaise?'Fixed price, whatever the rate of the day':'Enter the price a piece';
  if(!v.ratePaise)return 'Enter a rate, or leave it blank for price on request';
  if(r.mode==='piece')return `${money(v.ratePaise)} a piece${r.weight?` · ${num(r.weight)} g`:''}`;
  if(!v.weightMg)return `Weight not set: the buyer sees ${money(v.ratePaise)} / ${unitLabel(v.rateUnit)} and you confirm the price on order`;
  const per=`${money(v.ratePaise)} / ${unitLabel(v.rateUnit)}`;
  if(!v.touchBps)return `${num(r.weight??0)} g × ${per}`;
  const fine=Math.round(v.weightMg*(v.touchBps+v.wastageBps)/10000)/1000;
  return `${num(r.weight??0)} g × (${num(r.touch??0,2)}%${r.wastage?` + ${num(r.wastage,2)}% wastage`:''}) = ${num(fine)} g fine × ${per}`}
 let cheapest=$derived(rows.map(r=>unitPaise(toVariant(r))).filter(x=>x>0).sort((a,b)=>a-b)[0]??0);
</script>
 <section class="form-card grid gap-4">
  <div class="flex flex-wrap items-end justify-between gap-2">
   <div><h3 class="flex items-center gap-2 font-semibold"><Layers class="size-4"/>Variants and prices</h3><p class="label text-xs">{note}</p></div>
   <p class="label text-sm">{rows.length} variant{rows.length===1?'':'s'}{cheapest?` · from ${money(cheapest)}`:''}</p>
  </div>
  <div class="grid gap-4">
   {#each rows as r,i (i)}{@const v=toVariant(r)}{@const unit=unitPaise(v)}
   <div class="overflow-hidden rounded-xl border bg-white dark:bg-card">
    <div class="flex items-center gap-2 border-b bg-muted/40 px-3 py-2">
     <span class="grid size-6 shrink-0 place-items-center rounded-full bg-black text-xs font-semibold text-white tabular-nums">{i+1}</span>
     <Input class="h-9 flex-1 border-transparent bg-transparent font-medium shadow-none focus-visible:bg-white" aria-label={`Variant ${i+1} name`} maxlength={80} placeholder={suggest(r)||'Name it, e.g. 92.5 touch · 10 g'} bind:value={r.name}/>
     {#if rows.length<20}<Button type="button" size="icon" variant="ghost" aria-label="Copy this variant" title="Copy: another weight or touch of the same design" onclick={()=>duplicate(i)}><Copy/></Button>{/if}
     <Button type="button" size="icon" variant="ghost" class="text-destructive" aria-label="Remove variant" disabled={rows.length<=min} onclick={()=>rows.splice(i,1)}><Trash2/></Button>
    </div>
    <div class="grid gap-4 p-3 md:grid-cols-[minmax(0,1fr)_15rem]">
     <div class="grid content-start gap-3">
      <div class="grid grid-cols-3 gap-1 rounded-lg bg-muted p-1" role="radiogroup" aria-label={`How variant ${i+1} is priced`}>
       {#each modes as [m,label,about,Icon] (m)}<button type="button" role="radio" aria-checked={r.mode===m} class={['grid justify-items-center gap-0.5 rounded-md px-2 py-1.5 text-center text-sm font-medium transition',r.mode===m?'bg-white text-black shadow-sm dark:bg-card':'text-muted-foreground hover:text-black']} onclick={()=>setMode(r,m)}><span class="inline-flex items-center gap-1.5"><Icon class="size-4 shrink-0"/>{label}</span><span class="hidden text-[11px] font-normal opacity-70 sm:block">{about}</span></button>{/each}
      </div>
      {#if r.mode==='weight'}
       <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
        <label class="field"><span class="label text-xs">Touch (%)</span><Input type="number" min="0" max="100" step="0.01" placeholder="92.5" bind:value={r.touch}/></label>
        <label class="field"><span class="label text-xs">Wastage (%)</span><Input type="number" min="0" max="100" step="0.01" placeholder="0" bind:value={r.wastage}/></label>
        <label class="field"><span class="label text-xs">Weight a piece (g)</span><Input type="number" min="0" step="0.001" placeholder="Not known yet" bind:value={r.weight}/></label>
        <div class="field"><span class="label text-xs">Rate (₹)</span><div class="flex"><Input class="min-w-0 rounded-r-none" type="number" min="0" step="0.01" aria-label="Rate" bind:value={r.rate}/><div class="flex rounded-r-md border border-l-0" role="radiogroup" aria-label="Rate for">{#each [['g','/ g'],['kg','/ kg']] as [u,label] (u)}<button type="button" role="radio" aria-checked={r.unit===u} class={['px-2 text-xs font-medium',r.unit===u?'bg-black text-white':'text-muted-foreground hover:bg-muted']} onclick={()=>r.unit=u as RateUnit}>{label}</button>{/each}</div></div></div>
       </div>
       <p class="label text-xs">{r.touch?'Rate of fine: weight × (touch + wastage) × rate.':'No touch (an imitation metal): weight × rate.'} Weight left blank: the buyer sees the rate and you confirm the price.</p>
      {:else if r.mode==='piece'}
       <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
        <label class="field"><span class="label text-xs">Rate a piece (₹)</span><Input type="number" min="0" step="0.01" bind:value={r.rate}/></label>
        <label class="field"><span class="label text-xs">Touch (%) · optional</span><Input type="number" min="0" max="100" step="0.01" bind:value={r.touch}/></label>
        <label class="field"><span class="label text-xs">Weight (g) · optional</span><Input type="number" min="0" step="0.001" bind:value={r.weight}/></label>
       </div>
      {:else}
       <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
        <label class="field"><span class="label text-xs">Price a piece (₹)</span><Input type="number" min="0" step="0.01" bind:value={r.price}/></label>
        <label class="field"><span class="label text-xs">Touch (%) · optional</span><Input type="number" min="0" max="100" step="0.01" bind:value={r.touch}/></label>
        <label class="field"><span class="label text-xs">Weight (g) · optional</span><Input type="number" min="0" step="0.001" bind:value={r.weight}/></label>
       </div>
      {/if}
      <div class="flex flex-wrap items-end gap-3">
       <label class="field w-32"><span class="label text-xs">Least order (pcs)</span><Input type="number" min="0" step="1" placeholder="1" bind:value={r.minQty}/></label>
       <div class="field"><span class="label text-xs">Availability</span><div class="flex rounded-md border p-0.5" role="radiogroup" aria-label="Availability">{#each [[true,'In stock'],[false,'Made to order']] as [on,label] (label)}<button type="button" role="radio" aria-checked={r.inStock===on} class={['rounded px-2.5 py-1 text-sm font-medium',r.inStock===on?'bg-black text-white':'text-muted-foreground hover:bg-muted']} onclick={()=>r.inStock=on as boolean}>{label}</button>{/each}</div></div>
      </div>
     </div>
     <aside class="grid content-start gap-1 rounded-lg bg-muted/60 p-3">
      <span class="label text-xs">A buyer pays</span>
      <span class="text-2xl font-semibold tracking-tight tabular-nums">{unit?money(unit):v.ratePaise&&r.mode==='weight'?`${money(v.ratePaise)} / ${unitLabel(v.rateUnit)}`:'On request'}</span>
      <span class="label text-xs">{unit?'a piece':v.ratePaise&&r.mode==='weight'?'weighed on order':'you say the price on order'}{r.minQty&&r.minQty>1?` · at least ${r.minQty} pcs`:''}</span>
      <p class="mt-1 border-t pt-2 text-xs leading-relaxed text-muted-foreground">{workings(r)}</p>
     </aside>
    </div>
    {#if r.mode!=='fixed'}<div class="grid gap-2 border-t px-3 py-3">
     <div class="flex flex-wrap items-center justify-between gap-2"><div><p class="text-sm font-medium">Bulk prices</p><p class="label text-xs">Bigger orders get {r.mode==='weight'?'a lower wastage or rate':'a lower rate'}. Blank rate: the variant's own.</p></div>
      {#if r.tiers.length<10}<Button type="button" size="sm" variant="outline" onclick={()=>addTier(r)}><Plus data-icon="inline-start"/>Add bulk price</Button>{/if}</div>
     {#if r.tiers.length}<div class="overflow-x-auto"><table class="w-full text-sm">
      <thead><tr class="label text-left text-xs"><th class="py-1 pr-2 font-normal">From (pcs)</th>{#if r.mode==='weight'}<th class="py-1 pr-2 font-normal">Wastage (%)</th>{/if}<th class="py-1 pr-2 font-normal">Rate (₹{r.mode==='weight'?` / ${unitLabel(v.rateUnit)}`:' a piece'})</th><th class="py-1 pr-2 text-right font-normal">A piece</th><th class="w-8"></th></tr></thead>
      <tbody>{#each r.tiers as t,k (k)}{@const tp=unitPaise(at(v,Math.round(t.min||0)))}<tr>
       <td class="py-1 pr-2"><Input class="h-8 min-w-20" type="number" min="2" step="1" aria-label="From pieces" bind:value={t.min}/></td>
       {#if r.mode==='weight'}<td class="py-1 pr-2"><Input class="h-8 min-w-20" type="number" min="0" max="100" step="0.01" aria-label="Wastage" bind:value={t.wastage}/></td>{/if}
       <td class="py-1 pr-2"><Input class="h-8 min-w-24" type="number" min="0" step="0.01" aria-label="Rate" placeholder={r.rate?String(r.rate):''} bind:value={t.rate}/></td>
       <td class="py-1 pr-2 text-right whitespace-nowrap tabular-nums">{tp?money(tp):'on request'}{#if tp&&unit&&tp<unit}<span class="ml-1 text-xs text-emerald-600">−{Math.round((1-tp/unit)*100)}%</span>{/if}</td>
       <td class="py-1"><Button type="button" size="icon-sm" variant="ghost" class="text-destructive" aria-label="Remove bulk price" onclick={()=>r.tiers.splice(k,1)}><X/></Button></td>
      </tr>{/each}</tbody></table></div>{/if}
    </div>{/if}
   </div>{/each}
  </div>
  {#if rows.length<20}<Button type="button" variant="outline" class="justify-self-start border-dashed" onclick={()=>rows.push(toRow(blankVariant()))}><Plus data-icon="inline-start"/>Add a variant</Button>{/if}
 </section>

