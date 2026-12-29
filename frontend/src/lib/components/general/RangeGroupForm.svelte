<script lang="ts">
 import { Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { familyIds, grams, shownUnit, toUnit, fromUnit, unitStep, groupAncestors, groupPath, groupRange, groupsInside, inRange, rangeLabel, stockChip, type ERPRecord, type Metal, type RangeGroup } from '$lib/types';
 import { title, titleWords } from '$lib/validate';
 // One group: its name, the group it sits in, a touch range or none, the minimum for each product, and its products, each of which can
 // have its own minimum (blank: the group's). Without a range it takes the range of the group it sits in, else every touch: a plain
 // group such as Chain. group: the one being edited, null for a new one; parent: where a new one goes. imitation: the metal has no
 // touch, so its groups have no range. groups: the metal's groups. products: every product of the metal.
 let {open=$bindable(),group,parent='',metal,imitation,groups,products,store}: {open:boolean;group:RangeGroup|null;parent?:string;metal:Metal;imitation:boolean;groups:RangeGroup[];products:ERPRecord[];store:WorkspaceStore}=$props();
 const first=(()=>group)();
 const begin=(()=>({parent,imitation}))();
 let name=$state(first?.name??'');
 let inside=$state(first?.parent??begin.parent);
 // A new group inside another takes its range at first; a new top one asks for one.
 let ranged=$state(!begin.imitation&&(first?first.maxTouchBps>0:!begin.parent));
 let from=$state<number|null|undefined>(first&&first.maxTouchBps?first.minTouchBps/100:undefined);
 let to=$state<number|null|undefined>(first&&first.maxTouchBps?first.maxTouchBps/100:undefined);
 // Minimums are typed in the metal's unit (Settings → Metals), g or kg.
 const wUnit=shownUnit();
 let minStock=$state<number|null|undefined>(first?toUnit(first.minStockMg,wUnit):undefined);
 // A group inside this one is part of it: a product one of them holds stays there, shown here but not to tick (held below).
 const below=(()=>new Map(first?groupsInside(groups,first).flatMap(k=>(k.productIds??[]).map(id=>[id,k] as const)):[]))();
 const startIds=(first?.productIds??[]).filter(id=>!below.has(id));
 let ids=$state([...startIds]);
 // Each ticked product's own minimum in the metal's unit; blank follows the group's.
 let mins=$state<Record<string,number|null|undefined>>(Object.fromEntries(Object.entries(first?.productMins??{}).map(([id,mg])=>[id,toUnit(mg,wUnit)])));let query=$state('');let busy=$state(false);let error=$state('');let confirmDrop=$state(false);
 const filled=(n:number|null|undefined)=>n!=null&&String(n)!=='';
 // Where it can go: the top, or any group of the metal but itself and the groups inside it.
 let places=$derived(groups.filter(g=>!first||(g.id!==first.id&&!groupAncestors(groups,g).some(a=>a.id===first.id))).map(g=>({id:g.id,path:groupPath(groups,g)})).sort((a,b)=>a.path.localeCompare(b.path)));
 // The range it would take from where it sits, when it has none of its own.
 let above=$derived.by(()=>{const p=groups.find(g=>g.id===inside);return p?groupRange(groups,p):null});
 let own=$derived(ranged&&filled(to)?{minTouchBps:Math.round(Number(from||0)*100),maxTouchBps:Math.round(Number(to)*100)}:null);
 let valid=$derived(!ranged||(!!own&&own.minTouchBps>=0&&own.maxTouchBps>=1&&own.maxTouchBps<=10000&&own.minTouchBps<=own.maxTouchBps));
 // The touches it counts: its own range, the one above it, or every touch (null).
 let range=$derived(ranged?(valid?own:null):above);
 // A product's stock lines it counts: where its stock goes in this group.
 const inside_=(p:ERPRecord)=>ranged&&!valid?[]:p.stocks.filter(s=>!range||inRange(range,s.touchBps));
 const held=(p:ERPRecord)=>inside_(p).reduce((sum,s)=>sum+s.weightMg,0);
 // A group inside another lists only the products of the group it sits in, not every product: a no-range group inside Chain 50–60
 // lists Chain 50–60's products, at its touches. Those are its own and those of the groups inside it, so a product moved down into
 // one (it leaves the group above, nestProducts) is still listed. When that group holds none, the nearest group above with products
 // decides; none: every product. from_: that group and its products, null at the top.
 const fromOf=(id:string)=>{const p=groups.find(g=>g.id===id);return p?[p,...groupAncestors(groups,p)].map(g=>({group:g,ids:familyIds(groups,g)})).find(x=>x.ids.length)??null:null};
 let from_=$derived(fromOf(inside));
 let parentGroup=$derived(groups.find(g=>g.id===inside));
 // Moved into another group: ticks outside its products go, but those the group held when opened stay listed (marked) to untick.
 function moved(id:string){const f=fromOf(id);if(f)ids=ids.filter(x=>f.ids.includes(x)||startIds.includes(x))}
 const outside=(x:ERPRecord)=>!!from_&&!from_.ids.includes(x.id);
 // Products already in the group come first and stay put while ticking.
 const order=(()=>[...products].sort((a,b)=>Number(startIds.includes(b.id))-Number(startIds.includes(a.id))||a.name.localeCompare(b.name)))();
 let listed=$derived(order.filter(x=>(!outside(x)||startIds.includes(x.id))&&`${x.name} ${x.code} ${x.category}`.toLowerCase().includes(query.trim().toLowerCase())));
 let total=$derived(products.filter(p=>ids.includes(p.id)).reduce((sum,p)=>sum+held(p),0));
 const plain=(n:number|null|undefined,blank:string)=>filled(n)?String(Number(n)):blank;
 let kids=$derived(first?groups.filter(g=>g.parent===first.id).length:0);
 // Ticks every listed product (a search narrows it), or unticks them.
 function tickListed(on:boolean){const shown=listed.map(x=>x.id).filter(id=>!below.has(id));ids=on?[...new Set([...ids,...shown])]:ids.filter(id=>!shown.includes(id))}
 async function run(call:()=>Promise<{message:string}>){error='';busy=true;try{toast.success((await call()).message);open=false}catch(err){error=(err as Error).message}finally{busy=false}}
 function apply(e:SubmitEvent){
  e.preventDefault();error='';
  if(titleWords(name).length<2||name.includes('/')){error='Enter a name such as Chain or Chain 50–60, without /.';return}
  if(!valid){error='Enter a purity range from low to high within 0–100%, such as 50 to 60, or choose No range.';return}
  const minimums=Object.fromEntries(ids.filter(id=>filled(mins[id])).map(id=>[id,fromUnit(Number(mins[id]),wUnit)]));
  if(Object.values(minimums).some(mg=>!(mg>=0))||Number(minStock||0)<0){error='Enter minimums of zero or more.';return}
  const r=ranged&&own?own:{minTouchBps:0,maxTouchBps:0};
  void run(()=>store.saveRangeGroup({id:first?.id??'',name:titleWords(name),metal,parent:inside||undefined,...r,minStockMg:fromUnit(Number(minStock||0),wUnit),productIds:ids,productMins:minimums}));
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>{first?`Edit ${first.name}`:'New group'}</Dialog.Title><Dialog.Description>Name it, put it inside another group if you like, give it a purity range or none, set the minimum for each product, and tick its products; a product can have its own minimum. Each product's stock at the purities the group counts, added together, is checked against its minimum, also stock bought or added later.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={apply}>
  <div class="grid gap-3 sm:grid-cols-2">
   <label class="field"><span class="label">Group name</span><Input required minlength={2} maxlength={60} placeholder={ranged?`e.g. Chain ${plain(from,'50')}–${plain(to,'60')}`:'e.g. Chain'} bind:value={name} oninput={title}/></label>
   <label class="field"><span class="label">Inside group</span><NativeSelect class="w-full" bind:value={inside} onchange={e=>moved(e.currentTarget.value)}><option value="">None: a top group</option>{#each places as p (p.id)}<option value={p.id}>{p.path}</option>{/each}</NativeSelect></label>
  </div>
  {#if !imitation}<div class="grid gap-3 sm:grid-cols-4">
   <div class="grid gap-1.5 sm:col-span-2"><span class="label">Purity range</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={String(ranged)} onValueChange={v=>{if(v)ranged=v==='true'}} aria-label="Purity range">{#each [[true,'From – to'],[false,'No range']] as const as [v,label] (label)}<ToggleGroup.Item value={String(v)} class="px-3">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    {#if !ranged}<span class="label">{above?`Counts purity ${rangeLabel(above)}, as the group it sits in.`:'Counts every purity, like a plain group such as Chain.'}</span>{/if}</div>
   {#if ranged}<label class="field"><span class="label">Purity from (%)</span><Input type="number" required min="0" max="100" step="0.01" placeholder="e.g. 50" bind:value={from}/></label>
   <label class="field"><span class="label">Purity to (%)</span><Input type="number" required min="0.01" max="100" step="0.01" placeholder="e.g. 60" bind:value={to}/></label>{/if}
  </div>{:else}<p class="label">{metal} has no purity: a group counts every product's whole stock.</p>{/if}
  <label class="field sm:max-w-64"><span class="label">Minimum for each product ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="0 = no alert" bind:value={minStock}/></label>
  <section class="grid gap-2">
   <div class="flex flex-wrap items-center gap-2"><div class="relative min-w-48 flex-1"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search products" placeholder="Search name, code or category…" bind:value={query} onkeydown={e=>{if(e.key==='Enter')e.preventDefault()}}/></div>
    <Button type="button" variant="outline" size="sm" disabled={!listed.length} onclick={()=>tickListed(true)}>Tick {query.trim()?'found':'all'}</Button><Button type="button" variant="ghost" size="sm" disabled={!ids.length} onclick={()=>tickListed(false)}>Untick {query.trim()?'found':'all'}</Button></div>
   {#if from_}<p class="label">Only the {from_.ids.length} product{from_.ids.length===1?'':'s'} of {groupPath(groups,from_.group)} and the groups inside it{from_.group.id===inside?'':', the nearest group above with products'}{range?`, at purity ${rangeLabel(range)}`:''}.</p>{/if}
   {#if parentGroup}<p class="rounded-md border border-emerald-200 bg-emerald-50 px-3 py-2 text-sm text-emerald-900">This group is part of {groupPath(groups,parentGroup)}: a product you tick here moves out of {parentGroup.name}{groupAncestors(groups,parentGroup).length?' and every group above it':''} and counts there through this group.</p>{/if}
   {#if below.size}<p class="label">Products a group inside this one holds are shown locked: they count here through that group. Untick them there to bring them up.</p>{/if}
   <ul class="max-h-72 overflow-y-auto rounded-md border">{#each listed as x (x.id)}{const lines=$derived(inside_(x))}{const held_=$derived(below.get(x.id))}<li><label class={['flex items-start gap-2 border-b px-3 py-2',held_?'opacity-70':'hover:bg-muted']}><Checkbox class="mt-1" disabled={!!held_} checked={!!held_||ids.includes(x.id)} onCheckedChange={v=>ids=v?[...ids,x.id]:ids.filter(id=>id!==x.id)}/>
    <span class="min-w-0 flex-1"><span class="block truncate font-medium">{x.name}</span><span class="label">{x.code}</span>{#if held_}<span class="ml-2 rounded bg-sky-100 px-1.5 py-0.5 text-xs font-medium text-sky-900">In {groupPath(groups,held_)}</span>{:else if outside(x)}<span class="ml-2 rounded bg-amber-100 px-1.5 py-0.5 text-xs font-medium text-amber-900">Not in {from_?.group.name}</span>{/if}
     <span class="mt-1 block">{#each lines as s}<span class="mr-1 mb-1 inline-block rounded border px-1.5 py-0.5 text-xs tabular-nums">{stockChip(s)}</span>{:else}<span class="label">{ranged&&!valid?'Type the range to see its purities':'No stock it counts yet'}</span>{/each}</span></span>
    <span class="grid shrink-0 justify-items-end gap-1"><span class="num text-xs">{grams(held(x))}</span>{#if ids.includes(x.id)}<Input class="h-7 w-28 text-xs" type="number" min="0" step={unitStep(wUnit)} aria-label={`${x.name}: own minimum (${wUnit})`} title={`Its own minimum in this group (${wUnit}); blank uses the group's`} placeholder={`Min ${plain(minStock,'0')} ${wUnit}`} bind:value={mins[x.id]}/>{/if}</span></label></li>{:else}<li class="label px-3 py-2">No products found.</li>{/each}</ul>
   <span class="label tabular-nums">{ids.length} product{ids.length===1?'':'s'} ticked{ids.length?` · ${grams(total)} at ${range?`purity ${rangeLabel(range)}`:'every purity'}`:' · a group can hold only groups'}</span>
  </section>
  {#if error}<p class="text-destructive">{error}</p>{/if}
  {#if confirmDrop&&first}<div class="flex flex-wrap items-center gap-2 rounded-md border p-3"><p class="w-full">Delete {first.name}? Its products and their stock stay as they are{kids?`; the ${kids} group${kids===1?'':'s'} inside it move up a level`:''}.</p><Button type="button" variant="destructive" size="sm" disabled={busy} onclick={()=>run(()=>store.dropRangeGroup(first.id))}>{busy?'Deleting…':'Delete'}</Button><Button type="button" variant="ghost" size="sm" onclick={()=>confirmDrop=false}>Keep</Button></div>{/if}
  <div class="flex flex-wrap justify-end gap-2">{#if first}<Button type="button" variant="outline" class="mr-auto" disabled={busy} onclick={()=>confirmDrop=true}>Delete group</Button>{/if}<Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':'Save group'}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
