 <script lang="ts" module>
  import { rateRupees, rateSplit, type RetailPrice, type RetailUnit } from '$lib/types';
  // A product's retail price as the form types it: rupees and percent; variants as rows. toPrice gives what the API keeps.
  export interface PriceRow { id: string; name: string; wastage?: number; rate?: number; unit: RetailUnit; weight?: number }
  export const toRows = (p?: RetailPrice): { wastage?: number; rate?: number; unit: RetailUnit; rows: PriceRow[] } => ({
   wastage: p?.wastageBps ? p.wastageBps / 100 : undefined, rate: p?.ratePaise || p?.rateMilli ? rateRupees(p.ratePaise, p.rateMilli) : undefined, unit: p?.unit ?? '',
   rows: (p?.variants ?? []).map(v => ({ id: v.id, name: v.name, wastage: v.wastageBps ? v.wastageBps / 100 : undefined, rate: v.ratePaise || v.rateMilli ? rateRupees(v.ratePaise, v.rateMilli) : undefined, unit: v.unit ?? '', weight: v.weightMg ? v.weightMg / 1000 : undefined })),
  });
  const bps = (n?: number) => Math.round((n || 0) * 100);
  export const toPrice = (f: ReturnType<typeof toRows>): RetailPrice => { const r = rateSplit(f.rate); return { wastageBps: bps(f.wastage), ratePaise: r.paise, ...(r.milli ? { rateMilli: r.milli } : {}), unit: f.unit,
   variants: f.rows.filter(x => x.name.trim() || x.rate || x.wastage || x.weight).map(x => { const vr = rateSplit(x.rate); return { id: x.id, name: x.name.trim().replace(/\s+/g, ' '), wastageBps: bps(x.wastage), ratePaise: vr.paise, ...(vr.milli ? { rateMilli: vr.milli } : {}), unit: x.unit, weightMg: Math.round((x.weight || 0) * 1000) }; }) }; };
 </script>
<script lang="ts">
 import { Plus, Trash2 } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { retailUnits } from '$lib/types';
 // Products → Retail price: what a retail bill starts a line of this product with (backend retailprice.go). Wastage goes on the touch
 // (none for a metal without touch); the rate is labour a gram or a piece on the metal's value, or a fixed price a piece. Variants (a
 // size, a design) carry their own, and may name a weight. Statistics counts a retail line's profit against the purchase rate and wastage.
 let {value=$bindable(),imit=false}:{value:ReturnType<typeof toRows>;imit?:boolean}=$props();
 const rateLabel=(u:RetailUnit)=>u==='fixed'?'Price (₹ a piece)':u==='pc'?'Labour (₹ a piece)':'Labour (₹ / g)';
</script>
<div class="grid gap-3">
 <div class="grid gap-3 sm:grid-cols-3">
  {#if !imit}<label class="field"><span class="label">Retail wastage (%)</span><Input type="number" min="0" max="100" step="0.01" placeholder="0" bind:value={value.wastage}/></label>{/if}
  <label class="field"><span class="label">Rate by</span><NativeSelect class="w-full" bind:value={value.unit}>{#each retailUnits as [u,label] (u)}<option value={u}>{label}</option>{/each}</NativeSelect></label>
  <label class="field"><span class="label">{rateLabel(value.unit)}</span><Input type="number" min="0" step="0.001" placeholder="0" bind:value={value.rate}/></label>
 </div>
 <div class="grid gap-2">
  <span class="label">Variants (optional): a size or design with its own retail price. A retail bill picks one.</span>
  {#each value.rows as row,i (i)}<div class="grid grid-cols-2 gap-2 rounded-md border p-2 sm:grid-cols-[1fr_6rem_9rem_7rem_6rem_auto] sm:border-0 sm:p-0">
   <Input aria-label={`Variant ${i+1} name`} maxlength={60} placeholder="Name, e.g. 18 inch" bind:value={row.name}/>
   {#if !imit}<Input aria-label={`Variant ${i+1} wastage (%)`} type="number" min="0" max="100" step="0.01" placeholder="Wstg %" bind:value={row.wastage}/>{:else}<span></span>{/if}
   <NativeSelect class="w-full" aria-label={`Variant ${i+1} rate by`} bind:value={row.unit}>{#each retailUnits as [u,label] (u)}<option value={u}>{label}</option>{/each}</NativeSelect>
   <Input aria-label={`Variant ${i+1} ${rateLabel(row.unit)}`} type="number" min="0" step="0.001" placeholder="₹" bind:value={row.rate}/>
   <Input aria-label={`Variant ${i+1} weight (g)`} type="number" min="0" step="0.001" placeholder="Weight g" bind:value={row.weight}/>
   <Button type="button" variant="ghost" size="icon" aria-label={`Remove variant ${i+1}`} onclick={()=>value.rows.splice(i,1)}><Trash2/></Button>
  </div>{/each}
  <Button type="button" variant="outline" size="sm" class="justify-self-start" onclick={()=>value.rows.push({id:'',name:'',unit:value.unit})}><Plus data-icon="inline-start"/>Add variant</Button>
 </div>
</div>
