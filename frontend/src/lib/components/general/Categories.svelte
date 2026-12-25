<script lang="ts">
 import { onMount, untrack } from 'svelte';
 import { ArrowDown, ArrowUp, Plus, Check, Trash2, Undo2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { categoryColor, categoryPrice, countsPieces, settingsOf } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Settings → Metal and weights → Product categories: the company's own list, in its order, with an optional color per category.
 // A category typed on a product joins it by itself; here they are renamed, colored, ordered, added and removed (write access to
 // products; the API checks). A category taken off stays on the products that have it until they are edited.
 // Each may have a default price: what a gram (or a piece) costs, for its products with no purchase rate of their own. The
 // Products page, a product's total cost and Statistics' profit use it.
 let {store,canEdit=true}:{store:WorkspaceStore;canEdit?:boolean}=$props();
 // price is as typed, in rupees; an emptied box is null or undefined.
 type Row={name:string;color:string;price:number|null|undefined};
 const paise=(v:number|null|undefined)=>Math.round((v??0)*100);
 const fromStore=():Row[]=>store.categories.map(name=>({name,color:categoryColor(store.company,name),price:categoryPrice(store.categoryPrices,name)/100||undefined}));
 let per=$derived(countsPieces(settingsOf(store.company),store.metal)?'pc':'g');
 let rows=$state<Row[]>(untrack(fromStore));
 let fresh=$state('');let freshColor=$state('#2563eb');let freshUseColor=$state(false);let freshPrice=$state<number|null|undefined>();let busy=$state(false);
 const pack=(list:Row[])=>JSON.stringify(list.map(r=>[r.name,r.color,paise(r.price)]));
 let changed=$derived(pack(rows)!==pack(fromStore()));
 // The list as it is now, not as it was at sign-in: saving writes every price, and one set meanwhile on another device would
 // be written over. What is typed here already stays.
 onMount(()=>{const was=pack(rows);void store.loadCategories().then(()=>{if(pack(rows)===was)rows=fromStore()}).catch(()=>{})});
 function add(e?:SubmitEvent){e?.preventDefault();const name=fresh.trim().replace(/\s+/g,' ');if(!name)return;if(rows.some(r=>r.name.toLowerCase()===name.toLowerCase())){toast.error(`${name} is already on the list`);return}rows.push({name,color:freshUseColor?freshColor:'',price:freshPrice});fresh='';freshPrice=undefined;freshUseColor=false}
 function move(i:number,by:number){const j=i+by;if(j<0||j>=rows.length)return;[rows[i],rows[j]]=[rows[j],rows[i]]}
 async function save(){busy=true;try{const clean=rows.map(r=>({name:r.name.trim().replace(/\s+/g,' '),color:r.color,price:paise(r.price)})).filter(r=>r.name);const colors:Record<string,string>={},prices:Record<string,number>={};for(const r of clean){if(r.color)colors[r.name]=r.color;if(r.price)prices[r.name]=r.price}const reply=await store.saveCategories(clean.map(r=>r.name),colors,prices);rows=fromStore();toast.success(reply.message)}catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

{#snippet priceBox(row:{price:number|null|undefined},label:string)}<div class="flex h-9 w-36 shrink-0 items-center rounded-md border bg-background pr-2 text-sm focus-within:ring-2 focus-within:ring-ring/40" title="Default price: the cost of this category's products that have no purchase rate of their own"><span class="label pl-2.5">₹</span><Input type="number" min="0" max="1000000" step="0.01" inputmode="decimal" placeholder="Price" class="h-8 min-w-0 flex-1 border-0 bg-transparent px-1.5 text-right shadow-none focus-visible:ring-0" aria-label={label} bind:value={row.price}/><span class="label shrink-0">/ {per}</span></div>{/snippet}

<!-- Its own saves: changes here do not reach the settings around it. -->
<fieldset class="grid max-w-2xl gap-4" disabled={!canEdit} onchange={e=>e.stopPropagation()}>
 <ul class="grid gap-2">
  {#each rows as row,i (i)}<li class="flex flex-wrap items-center gap-2 max-sm:rounded-lg max-sm:border max-sm:p-2 sm:flex-nowrap">
   <span class="label w-6 text-right tabular-nums">{i+1}</span>
   {#if row.color}
    <div class="flex items-center gap-0.5">
     <input type="color" class="size-9 cursor-pointer rounded-md border bg-transparent p-1" aria-label={`Color for ${row.name||`category ${i+1}`}`} bind:value={row.color}/>
     <Button type="button" size="icon-xs" variant="ghost" aria-label={`Clear color for ${row.name||`category ${i+1}`}`} title="Clear color" onclick={()=>row.color=''}><X class="size-3.5"/></Button>
    </div>
   {:else}
    <label class="inline-flex h-9 shrink-0 cursor-pointer items-center gap-1.5 rounded-md border border-dashed px-2.5 text-xs text-muted-foreground hover:bg-muted" title="Choose color">
     <span class="size-3.5 rounded-full border border-muted-foreground/40"></span><span>Color</span>
     <input type="color" class="sr-only" value="#2563eb" oninput={e=>row.color=e.currentTarget.value}/>
    </label>
   {/if}
   <Input class="min-w-32 flex-1" aria-label={`Category ${i+1}`} maxlength={80} bind:value={row.name}/>
   {@render priceBox(row,`Default price of ${row.name||`category ${i+1}`}`)}
   <Button type="button" size="icon" variant="ghost" aria-label="Move up" disabled={i===0} onclick={()=>move(i,-1)}><ArrowUp/></Button>
   <Button type="button" size="icon" variant="ghost" aria-label="Move down" disabled={i===rows.length-1} onclick={()=>move(i,1)}><ArrowDown/></Button>
   <Button type="button" size="icon" variant="ghost" class="text-destructive" aria-label={`Remove ${row.name}`} onclick={()=>rows.splice(i,1)}><Trash2/></Button>
  </li>{/each}
 </ul>
 <form class="flex flex-wrap items-center gap-2" onsubmit={add}>
  {#if freshUseColor}
   <div class="flex items-center gap-0.5">
    <input type="color" class="size-9 cursor-pointer rounded-md border bg-transparent p-1" aria-label="New category color" bind:value={freshColor}/>
    <Button type="button" size="icon-xs" variant="ghost" aria-label="Clear new category color" title="Clear color" onclick={()=>freshUseColor=false}><X class="size-3.5"/></Button>
   </div>
  {:else}
   <label class="inline-flex h-9 shrink-0 cursor-pointer items-center gap-1.5 rounded-md border border-dashed px-2.5 text-xs text-muted-foreground hover:bg-muted" title="Choose color">
    <span class="size-3.5 rounded-full border border-muted-foreground/40"></span><span>Color</span>
    <input type="color" class="sr-only" value={freshColor} oninput={e=>{freshColor=e.currentTarget.value;freshUseColor=true}}/>
   </label>
  {/if}
  <Input class="min-w-44 flex-1" aria-label="New category" maxlength={80} placeholder="New category, such as Payal" bind:value={fresh}/>
  {@render priceBox({get price(){return freshPrice},set price(v){freshPrice=v}},'Default price of the new category')}
  <Button type="submit" variant="outline" disabled={!fresh.trim()}><Plus data-icon="inline-start"/>Add</Button>
 </form>
 <div class="flex flex-wrap gap-2"><Button disabled={busy||!changed} onclick={save}><Check data-icon="inline-start"/>{busy?'Saving…':'Save categories'}</Button>{#if changed}<Button type="button" variant="ghost" onclick={()=>rows=fromStore()}><Undo2 data-icon="inline-start"/>Undo changes</Button>{/if}</div>
<p class="label">The price is what one {per==='pc'?'piece':'gram'} costs you. A product with its own purchase rate keeps that; the others count their total cost, and their profit in Statistics, from it.</p>
{#if !rows.length}<p class="label">No categories yet. Add them here, or type a new one on a product.</p>{/if}
</fieldset>
