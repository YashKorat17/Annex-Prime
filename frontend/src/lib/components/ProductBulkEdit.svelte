<script lang="ts">
 import { Plus, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { uid, type BulkEdit, type ERPRecord } from '$lib/types';
 import { patterns, titleWords, title } from '$lib/validate';
 let {open=$bindable(),rows,categories,save}: {open:boolean;rows:ERPRecord[];categories:string[];save:(edit:BulkEdit)=>Promise<{message:string}>}=$props();
 // Inputs show rupees, percent and grams; each value is scaled to paise, hundredths of a percent or milligrams.
 const numbers=[['saleRatePaise','Sale rate (₹ / g)',100],['purchaseRatePaise','Purchase rate (₹ / g)',100],['saleWastageBps','Sale wastage (%)',100],['purchaseWastageBps','Purchase wastage (%)',100],['minStockMg','Minimum stock (g, 0 = no alert)',1000],['taxBps','Tax slab (%)',100]] as const;
 let groups=$state<{id:string;name:string;min?:number;max?:number;minStock?:number}[]>([]);let busy=$state(false);let error=$state('');
 async function apply(e:SubmitEvent){
  e.preventDefault();error='';
  const f=new FormData(e.currentTarget as HTMLFormElement);const s=(k:string)=>String(f.get(k)??'').trim();
  // A blank box leaves that value as it is; 0 is a value.
  const edit:BulkEdit={ids:rows.map(r=>r.id),stockGroups:groups.filter(g=>g.name.trim()||g.max).map(g=>({name:titleWords(g.name),minTouchBps:Math.round((g.min||0)*100),maxTouchBps:Math.round((g.max||0)*100),minStockMg:Math.round((g.minStock||0)*1000)}))};
  for(const [key,,by] of numbers)if(s(key)!=='')edit[key]=Math.round(Number(s(key))*by);
  if(s('category'))edit.category=titleWords(s('category'));
  if(s('hsn'))edit.hsn=s('hsn');
  if(edit.stockGroups.some(g=>!g.name||g.maxTouchBps<1||g.maxTouchBps>10000||g.minTouchBps>g.maxTouchBps)){error='Each stock group needs a name and a touch range from low to high within 0–100%.';return}
  if(Object.keys(edit).length===2&&!edit.stockGroups.length){error='Fill in at least one box or add a stock group.';return}
  busy=true;try{toast.success((await save(edit)).message);open=false}catch(err){error=(err as Error).message}finally{busy=false}
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>Edit {rows.length} product{rows.length===1?'':'s'}</Dialog.Title><Dialog.Description>Boxes left blank stay as they are on each product.</Dialog.Description></Dialog.Header>
 <ul class="label max-h-24 overflow-y-auto">{#each rows as r (r.id)}<li>{r.name} · {r.code}</li>{/each}</ul>
 <form class="grid gap-4" onsubmit={apply}>
  <div class="grid gap-4 sm:grid-cols-2">
   {#each numbers as [key,label,by]}<label class="field"><span class="label">{label}</span><Input name={key} type="number" min="0" max={key.endsWith('Bps')?100:undefined} step={by===1000?0.001:0.01}/></label>{/each}
   <label class="field"><span class="label">Category</span><Input name="category" maxlength={80} list="categories" oninput={title}/></label>
   <label class="field"><span class="label">HSN code</span><Input name="hsn" maxlength={8} pattern={patterns.hsn} inputmode="numeric" title="4–8 digits"/></label>
   <datalist id="categories">{#each categories as c}<option value={c}></option>{/each}</datalist>
  </div>
  <section class="grid gap-2"><div><h3 class="font-medium">Stock groups</h3><p class="label">Added to every product above. A product that already has a group of the same name takes the new range and minimum.</p></div>
   {#each groups as g,i (g.id)}<div class="grid grid-cols-2 gap-2 sm:grid-cols-[1fr_6rem_6rem_7rem_auto]">
    <Input aria-label="Group name" class="col-span-2 sm:col-span-1" maxlength={80} placeholder="e.g. Touch 40–50" bind:value={g.name} oninput={title}/>
    <Input aria-label="Touch from (%)" type="number" min="0" max="100" step="0.01" placeholder="From %" bind:value={g.min}/>
    <Input aria-label="Touch to (%)" type="number" min="0.01" max="100" step="0.01" placeholder="To %" bind:value={g.max}/>
    <Input aria-label="Minimum stock (g)" type="number" min="0" step="0.001" placeholder="Min g" bind:value={g.minStock}/>
    <Button type="button" variant="ghost" size="icon" aria-label="Remove stock group" onclick={()=>groups.splice(i,1)}><Trash2/></Button>
   </div>{/each}
   <Button type="button" variant="outline" size="sm" class="justify-self-start" onclick={()=>groups.push({id:uid(),name:''})}><Plus data-icon="inline-start"/>Add stock group</Button>
  </section>
  {#if error}<p class="text-destructive">{error}</p>{/if}
  <div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':`Save ${rows.length} product${rows.length===1?'':'s'}`}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
