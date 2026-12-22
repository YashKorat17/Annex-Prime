<script lang="ts">
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import RateInput from './RateInput.svelte';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { BulkEdit, ERPRecord } from '$lib/types';
 import { patterns } from '$lib/validate';
 // Touch ranges with a minimum are range groups now (Products → Range groups), not part of each product.
 let {open=$bindable(),rows,categories,save}: {open:boolean;rows:ERPRecord[];categories:string[];save:(edit:BulkEdit)=>Promise<{message:string}>}=$props();
 // Inputs show rupees, percent and grams; each value is scaled to paise, hundredths of a percent or milligrams.
 const numbers=[['saleRatePaise','Sale rate (₹)',100],['purchaseRatePaise','Purchase rate (₹)',100],['saleWastageBps','Sale wastage (%)',100],['purchaseWastageBps','Purchase wastage (%)',100],['minStockMg','Minimum stock (g, 0 = no alert)',1000],['taxBps','Tax slab (%)',100]] as const;
 let busy=$state(false);let error=$state('');
 async function apply(e:SubmitEvent){
  e.preventDefault();error='';
  const f=new FormData(e.currentTarget as HTMLFormElement);const s=(k:string)=>String(f.get(k)??'').trim();
  // A blank box leaves that value as it is; 0 is a value.
  const edit:BulkEdit={ids:rows.map(r=>r.id)};
  for(const [key,,by] of numbers)if(s(key)!=='')edit[key]=Math.round(Number(s(key))*by);
  if(s('category'))edit.category=s('category');
  if(s('hsn'))edit.hsn=s('hsn');
  if(Object.keys(edit).length===1){error='Fill in at least one box.';return}
  busy=true;try{toast.success((await save(edit)).message);open=false}catch(err){error=(err as Error).message}finally{busy=false}
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>Edit {rows.length} product{rows.length===1?'':'s'}</Dialog.Title><Dialog.Description>Boxes left blank stay as they are on each product.</Dialog.Description></Dialog.Header>
 <ul class="label max-h-24 overflow-y-auto">{#each rows as r (r.id)}<li>{r.name} · {r.code}</li>{/each}</ul>
 <form class="grid gap-4" onsubmit={apply}>
  <div class="grid gap-4 sm:grid-cols-2">
   {#each numbers as [key,label,by]}{#if key.endsWith('RatePaise')}<RateInput {label} name={key} min="0" places={2}/>{:else}<label class="field"><span class="label">{label}</span><Input name={key} type="number" min="0" max={key.endsWith('Bps')?100:undefined} step={by===1000?0.001:0.01}/></label>{/if}{/each}
   <label class="field"><span class="label">Category</span><NativeSelect class="w-full" name="category"><option value="">Leave as it is</option>{#each categories as c (c)}<option value={c}>{c}</option>{/each}</NativeSelect></label>
   <label class="field"><span class="label">HSN code</span><Input name="hsn" maxlength={8} pattern={patterns.hsn} inputmode="numeric" title="4–8 digits"/></label>
  </div>
  {#if error}<p class="text-destructive">{error}</p>{/if}
  <div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':`Save ${rows.length} product${rows.length===1?'':'s'}`}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
