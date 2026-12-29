<script lang="ts">
 import { gstSlabs, schemeLabels, slabLabel, startGST, type Industry } from '$lib/industry';
 import type { GSTSetup } from '$lib/types';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 // A business's GST setup (industry.ts): its registration, the slab and HSN or SAC a new product starts with, the industry's own rules and
 // its common rates to pick from. On registering, on a new company and under Settings → Business. gstin: the business's, as typed; with none
 // the business is not registered (the API refuses regular or composition without one).
 let {gst=$bindable(),industry,gstin='',compact=false}:{gst:GSTSetup;industry:Industry;gstin?:string;compact?:boolean}=$props();
 const pct=(bps:number)=>`${bps/100}%`;
 let slabs=$derived(gstSlabs.includes(gst.taxBps)?gstSlabs:[...gstSlabs,gst.taxBps].sort((a,b)=>a-b));
 function scheme(v:GSTSetup['scheme']){gst={...gst,scheme:v}}
 function pickRate(hsn:string,taxBps:number){gst={...gst,hsn,taxBps}}
 function itc(on:boolean){gst={...gst,itc:on||undefined,taxBps:on?1800:500}}
 function slab(on:boolean){gst={...gst,priceSlab:on?{...(industry.priceSlab??{limitPaise:250000,lowBps:500,highBps:1800})}:undefined}}
 function reset(){gst={...startGST(industry,gst.scheme)}}
 let mismatch=$derived(!gstin.trim()&&gst.scheme!=='none'?'With no GSTIN the business is not registered: choose Not registered, or enter the GSTIN.':gstin.trim()&&gst.scheme==='none'?'A business with a GSTIN is registered: choose Regular or Composition.':'');
</script>
<div class="grid gap-3">
 <div class="grid gap-1.5" role="radiogroup" aria-label="GST registration">
  <span class="label">GST registration</span>
  <div class="grid grid-cols-3 gap-1.5">{#each Object.entries(schemeLabels) as [v,name] (v)}<button type="button" role="radio" aria-checked={gst.scheme===v} class={['rounded-2xl border px-2 py-1.5 text-sm font-medium transition hover:bg-muted',gst.scheme===v&&'border-black ring-1 ring-black']} onclick={()=>scheme(v as GSTSetup['scheme'])}>{name}</button>{/each}</div>
  <span class="label text-xs">{gst.scheme==='composition'?'Composition: bills are bills of supply and charge no GST; purchases keep their seller\'s tax.':gst.scheme==='none'?'Not registered: bills charge no GST.':'Regular: bills charge GST by each product\'s slab, CGST + SGST inside the state, IGST outside it.'}</span>
  {#if mismatch}<span class="text-sm text-amber-800" role="status">{mismatch}</span>{/if}
 </div>
 {#if gst.scheme===''}
  <div class={['grid gap-3',!compact&&'sm:grid-cols-2']}>
   <label class="grid gap-1.5"><span class="label">Usual GST slab for new products</span><NativeSelect class="w-full" value={String(gst.taxBps)} onchange={e=>gst={...gst,taxBps:Number(e.currentTarget.value)}}>{#each slabs as b (b)}<option value={String(b)}>{pct(b)}</option>{/each}</NativeSelect></label>
   <label class="grid gap-1.5"><span class="label">Usual HSN or SAC</span><Input value={gst.hsn} inputmode="numeric" maxlength={8} pattern={'\\d{4,8}'} placeholder="e.g. 6109" oninput={e=>gst={...gst,hsn:e.currentTarget.value.replace(/\D/g,'')}}/></label>
  </div>
  {#if industry.priceSlab}<label class="flex items-start gap-2 text-sm"><Checkbox class="mt-0.5" checked={!!gst.priceSlab} onCheckedChange={v=>slab(v)}/><span><span class="font-medium">Tax {industry.key==='footwear'?'footwear':'garments'} by price</span><span class="label block text-xs">{slabLabel(gst.priceSlab??industry.priceSlab)} (GST 2.0). Products marked “taxed by price” take the slab on each bill line by what one {industry.piece.replace(/s$/,'')} comes to.</span></span></label>{/if}
  {#if industry.food}<label class="flex items-start gap-2 text-sm"><Checkbox class="mt-0.5" checked={!!gst.itc} onCheckedChange={v=>itc(v)}/><span><span class="font-medium">We take input tax credit</span><span class="label block text-xs">With input tax credit food service is 18%; without it 5% (most restaurants and outdoor caterers).</span></span></label>{/if}
  {#if industry.rates.length}<div class="grid gap-1.5"><span class="label">Common rates for {industry.name.toLowerCase()} · pick one to use it</span>
   <div class="flex flex-wrap gap-1.5">{#each industry.rates as r (r.label)}<button type="button" class={['rounded-full border px-2.5 py-0.5 text-xs hover:bg-muted',gst.hsn===r.hsn&&gst.taxBps===r.taxBps&&'border-black bg-black text-white hover:bg-black']} title={`HSN/SAC ${r.hsn}`} onclick={()=>pickRate(r.hsn,r.taxBps)}>{r.label} · {pct(r.taxBps)}</button>{/each}
    <button type="button" class="label rounded-full px-2 py-0.5 text-xs underline underline-offset-2" onclick={reset}>Industry default</button></div>
   <span class="label text-xs">Common GST 2.0 rates (from 22 September 2025). Each product keeps its own slab; check yours with your accountant.</span></div>{/if}
 {/if}
</div>
