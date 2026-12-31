<script lang="ts">
 import { PackagePlus, Pencil, TriangleAlert } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { canWrite, fromUnit, percent, toUnit, unitStep, unitWeight, type WeightUnit } from '$lib/types';
 import type { Shortage } from '$lib/stockcheck';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The invoice form's warning when a bill would take more than is there (stockcheck.ts): a product's stock at a touch, or what a
 // line's rack holds of it. Each shortfall can be filled from here, by what is short unless changed: the product's stock is added
 // to (Adjust stock, with the bill as the reason), or the rack is filled, from stock on no rack when there is enough of it (the
 // product's stock stays), else as new stock that goes on the rack and into the product's stock. The workspace then reloads and
 // the warning follows. Edit line opens the line to change it instead (less weight, another touch or rack); editLabel names it
 // where it opens the whole bill (a draft's page). work: the form is a work's (v1.83), whose product rows take their weight off stock
 // when it is saved: the words say so, and no rack is named.
 // current: answers once the page's own records show what was saved; until then a second press would add the same stock again.
 let {shortages,unit,imitation,code,store,onedit,editLabel='Edit line',work=false,current}:{shortages:Shortage[];unit:WeightUnit;imitation:boolean;code:string;store?:WorkspaceStore;onedit:(line:number)=>void;editLabel?:string;work?:boolean;current?:()=>Promise<void>}=$props();
 let role=$derived(store?.user?.role??'');
 let busy=$state('');
 // What to add, per shortfall, as typed; blank is what is short.
 let typed=$state<Record<string,{w?:number;p?:number}>>({});
 const qty=(mg:number,pcs:number)=>[mg||!pcs?unitWeight(mg,unit):'',pcs?`${pcs.toLocaleString('en-IN')} pcs`:''].filter(Boolean).join(' · ');
 const at=(s:Shortage)=>s.touchBps?` at ${percent(s.touchBps)}`:'';
 const amount=(s:Shortage)=>{const t=typed[s.key];return {mg:t?.w===undefined||t.w===null?s.shortMg:fromUnit(t.w,unit),pcs:imitation?(t?.p===undefined||t.p===null?s.shortPcs:Math.round(t.p)):0}};
 // A rack is filled from stock on no rack when that covers it; otherwise the weight is new stock.
 const fromStock=(s:Shortage)=>{const a=amount(s);return !!s.rack&&a.mg<=s.freeMg&&a.pcs<=s.freePcs};
 const allowed=(s:Shortage)=>canWrite(role,'products')&&(!s.rack||canWrite(role,'racks'));
 const lineWords=(s:Shortage)=>`${work?'Product':'Line'}${s.lines.length>1?'s':''} ${s.lines.map(i=>i+1).join(', ')}`;
 async function fill(s:Shortage){
  if(!store)return;const a=amount(s);
  if(a.mg<0||a.pcs<0||(!a.mg&&!a.pcs)){toast.error(`Enter what to add${imitation?': a weight or pieces':''}.`);return}
  busy=s.key;
  try{
   const reply=s.rack?await store.action(s.rack,'stock',{productId:s.product.id,touchBps:s.touchBps,weightMg:a.mg,pieces:a.pcs,keepStock:fromStock(s)})
    :await store.action(s.product,'stock',{delta:a.mg,pieces:a.pcs,touchBps:s.touchBps,reason:work?`Stock short for ${code||'a new work'}; added from the work`:`Stock short for ${code||'a new invoice'}; added from the invoice`});
   delete typed[s.key];toast.success(reply.message||'Stock saved');
   await current?.();
  }catch(e){toast.error((e as Error).message)}finally{busy=''}
 }
</script>
<div id="stock-short" class="grid gap-2 rounded-md border border-amber-600/60 bg-amber-50 px-3 py-2 text-sm text-amber-900 dark:bg-amber-950/40 dark:text-amber-100" role="alert">
 <p class="flex items-center gap-1.5 font-medium"><TriangleAlert class="size-4 shrink-0"/>{work?'Not enough stock: this work cannot be saved until it is there':'Not enough stock: this bill cannot be issued until it is there'}</p>
 <ul class="grid gap-2">{#each shortages as s (s.key)}{const a=$derived(amount(s))}<li class="grid gap-1.5 border-t border-amber-600/30 pt-2">
  <p><span class="font-medium">{lineWords(s)}:</span> {#if s.rack}Rack <strong>{s.rack.name}</strong> holds {qty(s.haveMg,s.havePcs)} of {s.product.name}{at(s)}; the bill takes {qty(s.needMg,s.needPcs)} from it.{:else}<strong>{s.product.name}</strong>{at(s)}: the {work?'work':'bill'} takes {qty(s.needMg,s.needPcs)}, stock holds {qty(s.haveMg,s.havePcs)}.{/if} <strong>{qty(s.shortMg,s.shortPcs)} short.</strong>
   {#if s.rack&&(s.freeMg||s.freePcs)}<span class="block text-xs opacity-80">{qty(s.freeMg,s.freePcs)} of it is in stock on no rack.</span>{/if}</p>
  {#if allowed(s)&&store}<div class="flex flex-wrap items-center gap-2">
   <label class="flex items-center gap-1.5"><span class="sr-only">Weight to add ({unit})</span><Input class="h-8 w-32 bg-background" type="number" min="0" step={unitStep(unit)} inputmode="decimal" value={typed[s.key]?.w??toUnit(s.shortMg,unit)} oninput={e=>typed[s.key]={...typed[s.key],w:e.currentTarget.valueAsNumber}}/><span class="text-xs">{unit}</span></label>
   {#if imitation}<label class="flex items-center gap-1.5"><span class="sr-only">Pieces to add</span><Input class="h-8 w-24 bg-background" type="number" min="0" step="1" inputmode="numeric" value={typed[s.key]?.p??s.shortPcs} oninput={e=>typed[s.key]={...typed[s.key],p:e.currentTarget.valueAsNumber}}/><span class="text-xs">pcs</span></label>{/if}
   <Button type="button" size="sm" disabled={!!busy} onclick={()=>fill(s)}><PackagePlus data-icon="inline-start"/>{busy===s.key?'Saving…':s.rack?(fromStock(s)?`Place on ${s.rack.name} from stock`:`Add to ${s.rack.name} and stock`):'Add to stock'}</Button>
   <Button type="button" size="sm" variant="ghost" onclick={()=>onedit(s.lines[0])}><Pencil data-icon="inline-start"/>{editLabel}</Button>
  </div>
  <p class="text-xs opacity-80">{s.rack?(fromStock(s)?`Places ${qty(a.mg,a.pcs)} of the stock in hand on rack ${s.rack.name}; the product's stock stays as it is.`:`Adds ${qty(a.mg,a.pcs)} to rack ${s.rack.name} and to the product's stock${at(s)}.`):`Adds ${qty(a.mg,a.pcs)} to the product's stock${at(s)}, with this ${work?'work':'invoice'} as the reason.`}</p>
  {:else}<div class="flex flex-wrap items-center gap-2"><span class="text-xs">{work?'Your role cannot change stock: lower the weight, or ask an owner or manager.':store?'Your role cannot change stock or racks: change the line, or ask an owner or manager.':'Change the line, or add the stock on the product.'}</span><Button type="button" size="sm" variant="ghost" onclick={()=>onedit(s.lines[0])}><Pencil data-icon="inline-start"/>{editLabel}</Button></div>{/if}
 </li>{/each}</ul>
</div>
