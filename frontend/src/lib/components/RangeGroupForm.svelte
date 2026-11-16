<script lang="ts">
 import { Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { grams, inRange, minIn, rangeLabel, stockChip, type ERPRecord, type Metal, type RangeGroup } from '$lib/types';
 import { title, titleWords } from '$lib/validate';
 // One range group: its name, touch range and minimum for each product, and the products it holds, each of which can have its own
 // minimum (blank: the group's). group: the one being edited, null for a new one.
 // products: every product of the metal.
 let {open=$bindable(),group,metal,products,store}: {open:boolean;group:RangeGroup|null;metal:Metal;products:ERPRecord[];store:WorkspaceStore}=$props();
 const first=(()=>group)();
 let name=$state(first?.name??'');
 let from=$state<number|null|undefined>(first?first.minTouchBps/100:undefined);
 let to=$state<number|null|undefined>(first?first.maxTouchBps/100:undefined);
 let minStock=$state<number|null|undefined>(first?first.minStockMg/1000:undefined);
 const startIds=first?.productIds??[];
 let ids=$state([...startIds]);
 // Each ticked product's own minimum in grams; blank follows the group's.
 let mins=$state<Record<string,number|null|undefined>>(Object.fromEntries(Object.entries(first?.productMins??{}).map(([id,mg])=>[id,mg/1000])));let query=$state('');let busy=$state(false);let error=$state('');let confirmDrop=$state(false);
 const filled=(n:number|null|undefined)=>n!=null&&String(n)!=='';
 let range=$derived(filled(to)?{minTouchBps:Math.round(Number(from||0)*100),maxTouchBps:Math.round(Number(to)*100)}:null);
 let valid=$derived(!!range&&range.minTouchBps>=0&&range.maxTouchBps>=1&&range.maxTouchBps<=10000&&range.minTouchBps<=range.maxTouchBps);
 // A product's stock lines in the typed range: where its stock goes in this group.
 const inside=(p:ERPRecord)=>valid&&range?p.stocks.filter(s=>inRange(range!,s.touchBps)):[];
 const held=(p:ERPRecord)=>inside(p).reduce((sum,s)=>sum+s.weightMg,0);
 // Products already in the group come first and stay put while ticking.
 const order=(()=>[...products].sort((a,b)=>Number(startIds.includes(b.id))-Number(startIds.includes(a.id))||a.name.localeCompare(b.name)))();
 let listed=$derived(order.filter(x=>`${x.name} ${x.code} ${x.group} ${x.category}`.toLowerCase().includes(query.trim().toLowerCase())));
 let total=$derived(products.filter(p=>ids.includes(p.id)).reduce((sum,p)=>sum+held(p),0));
 const plain=(n:number|null|undefined,blank:string)=>filled(n)?String(Number(n)):blank;
 // Ticks every listed product (a search narrows it), or unticks them.
 function tickListed(on:boolean){const shown=listed.map(x=>x.id);ids=on?[...new Set([...ids,...shown])]:ids.filter(id=>!shown.includes(id))}
 async function run(call:()=>Promise<{message:string}>){error='';busy=true;try{toast.success((await call()).message);open=false}catch(err){error=(err as Error).message}finally{busy=false}}
 function apply(e:SubmitEvent){
  e.preventDefault();error='';
  if(titleWords(name).length<2){error='Enter a name such as Chain 50–60.';return}
  if(!valid||!range){error='Enter a touch range from low to high within 0–100%, such as 50 to 60.';return}
  if(!ids.length){error='Tick at least one product.';return}
  const own=Object.fromEntries(ids.filter(id=>filled(mins[id])).map(id=>[id,Math.round(Number(mins[id])*1000)]));
  if(Object.values(own).some(mg=>!(mg>=0))||Number(minStock||0)<0){error='Enter minimums of zero or more.';return}
  void run(()=>store.saveRangeGroup({id:first?.id??'',name:titleWords(name),metal,...range!,minStockMg:Math.round(Number(minStock||0)*1000),productIds:ids,productMins:own}));
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>{first?`Edit ${first.name}`:'New range group'}</Dialog.Title><Dialog.Description>Name it, set its touch range and the minimum for each product, and tick its products; a product can have its own minimum. Each product's stock at the touches in the range, added together, is checked against its minimum, also stock bought or added later.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={apply}>
  <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
   <label class="field col-span-2 sm:col-span-1"><span class="label">Group name</span><Input required minlength={2} maxlength={60} placeholder={`e.g. Chain ${plain(from,'50')}–${plain(to,'60')}`} bind:value={name} oninput={title}/></label>
   <label class="field"><span class="label">Touch from (%)</span><Input type="number" required min="0" max="100" step="0.01" placeholder="e.g. 50" bind:value={from}/></label>
   <label class="field"><span class="label">Touch to (%)</span><Input type="number" required min="0.01" max="100" step="0.01" placeholder="e.g. 60" bind:value={to}/></label>
   <label class="field"><span class="label">Minimum for each product (g)</span><Input type="number" min="0" step="0.001" placeholder="0 = no alert" bind:value={minStock}/></label>
  </div>
  <section class="grid gap-2">
   <div class="flex flex-wrap items-center gap-2"><div class="relative min-w-48 flex-1"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search products" placeholder="Search name, code, group or category…" bind:value={query} onkeydown={e=>{if(e.key==='Enter')e.preventDefault()}}/></div>
    <Button type="button" variant="outline" size="sm" disabled={!listed.length} onclick={()=>tickListed(true)}>Tick {query.trim()?'found':'all'}</Button><Button type="button" variant="ghost" size="sm" disabled={!ids.length} onclick={()=>tickListed(false)}>Untick {query.trim()?'found':'all'}</Button></div>
   <ul class="max-h-72 overflow-y-auto rounded-md border">{#each listed as x (x.id)}{@const lines=inside(x)}<li><label class="flex items-start gap-2 border-b px-3 py-2 hover:bg-muted"><input class="mt-1" type="checkbox" checked={ids.includes(x.id)} onchange={e=>ids=e.currentTarget.checked?[...ids,x.id]:ids.filter(id=>id!==x.id)}/>
    <span class="min-w-0 flex-1"><span class="block truncate font-medium">{x.name}</span><span class="label">{[x.code,x.group].filter(Boolean).join(' · ')}</span>
     <span class="mt-1 block">{#each lines as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{stockChip(s)}</span>{:else}<span class="label">{valid?'No stock in this range yet':'Type the range to see its touches'}</span>{/each}</span></span>
    <span class="grid shrink-0 justify-items-end gap-1"><span class="num text-xs">{grams(held(x))}</span>{#if ids.includes(x.id)}<Input class="h-7 w-28 text-xs" type="number" min="0" step="0.001" aria-label={`${x.name}: own minimum (g)`} title="Its own minimum in this group (g); blank uses the group's" placeholder={`Min ${plain(minStock,'0')} g`} bind:value={mins[x.id]}/>{/if}</span></label></li>{:else}<li class="label px-3 py-2">No products found.</li>{/each}</ul>
   <span class="label tabular-nums">{ids.length} product{ids.length===1?'':'s'} ticked{valid&&range?` · ${grams(total)} at touch ${rangeLabel(range)}`:''}</span>
  </section>
  {#if error}<p class="text-destructive">{error}</p>{/if}
  {#if confirmDrop&&first}<div class="flex flex-wrap items-center gap-2 rounded-md border p-3"><p class="w-full">Delete {first.name}? Its products and their stock stay as they are.</p><Button type="button" variant="destructive" size="sm" disabled={busy} onclick={()=>run(()=>store.dropRangeGroup(first.id))}>{busy?'Deleting…':'Delete'}</Button><Button type="button" variant="ghost" size="sm" onclick={()=>confirmDrop=false}>Keep</Button></div>{/if}
  <div class="flex flex-wrap justify-end gap-2">{#if first}<Button type="button" variant="outline" class="mr-auto" disabled={busy} onclick={()=>confirmDrop=true}>Delete group</Button>{/if}<Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':'Save group'}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
