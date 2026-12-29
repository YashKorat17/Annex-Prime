<script lang="ts">
 import { untrack } from 'svelte';
 import { Check, FlaskConical, ImagePlus, Plus, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { needPlaces, placeName, savePlace, touchPlaces } from '$lib/touch.svelte';
 import { grams, imageSrc, inStockMg, percent, samplesMg, today, type Line, type TouchTest } from '$lib/types';
 import { titleWords } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Give for touch on an invoice's form: the ticked products go to one touch place at a time, each with the weight of its own sample and
 // how that weight counts. Many products for many places are given a few at a time: every line shows where it has gone already, and the
 // window stays open while some have not. What is given is on the form at once (give), and is saved with the invoice.
 // out: the bill takes stock out. picked: the lines ticked on the form.
 let {open=$bindable(false),lines,picked=[],out,store,give,takeBack}:{open?:boolean;lines:Line[];picked?:number[];out:boolean;store?:WorkspaceStore;give:(tests:Map<number,TouchTest>)=>void;takeBack:(line:number,test:number)=>void}=$props();
 // The place and the way chosen last stand ready the next time.
 const remember='annexprime-touch-give';
 const last=(()=>{try{return JSON.parse(localStorage.getItem(remember)??'{}') as {place?:string;before?:boolean}}catch{return {}}})();
 let place=$state(last.place??'');let before=$state(!!last.before);let find=$state('');let adding=$state(false);
 let ticked=$state<number[]>([]);let each=$state<number>();let own=$state<Record<number,{weight?:number;before?:boolean}>>({});
 let given=$state(today());let note=$state('');let photos=$state<string[]>([]);let uploading=$state(false);let error=$state('');
 $effect(()=>{if(open)untrack(()=>{error='';own={};each=undefined;note='';photos=[];given=today();find='';
  ticked=picked.length?[...picked]:lines.length===1?[0]:[];
  void needPlaces().then(()=>{if(!touchPlaces.open.some(p=>p.id===place))place=touchPlaces.open.length===1?touchPlaces.open[0].id:''}).catch(e=>{error=(e as Error).message})})});
 let words=$derived(find.trim().toLowerCase());
 let places=$derived(touchPlaces.open.filter(p=>!words||p.name.toLowerCase().includes(words)||p.id===place));
 let isNew=$derived(words.length>0&&!touchPlaces.open.some(p=>p.name.toLowerCase()===words));
 async function addPlace(){const name=titleWords(find);if(!name||adding)return;adding=true;error='';
  try{const r=await savePlace(name);place=r.data.id;find=''}catch(e){error=(e as Error).message}finally{adding=false}}
 const ways:[boolean,string,string][]=[[false,'After Remove','The invoice keeps its weight. Only stock is less by the sample.'],[true,'Before Remove','The sample comes off the invoice’s weight and off stock.']];
 const mgOf=(i:number)=>Math.round((own[i]?.weight??each??0)*1000);
 const beforeOf=(i:number)=>own[i]?.before??before;
 // What giving line i now leaves on the invoice and moves in stock, all its samples counted.
 const after=(i:number)=>{const mg=mgOf(i),was=beforeOf(i),net=lines[i].netWeightMg-(was?mg:0);return {net,stock:inStockMg({tests:[...(lines[i].tests??[]),{id:'',placeId:'',weightMg:mg,before:was,given:''}]},net,out)}};
 const problem=(i:number)=>{const mg=mgOf(i),a=after(i);return mg<0?'A sample cannot weigh less than nothing.':a.net<1||samplesMg(lines[i],false)+(beforeOf(i)?0:mg)>a.net?'Its samples weigh more than the product.':(lines[i].tests?.length??0)>=10?'A product goes to up to 10 places.':''};
 const tick=(i:number,on:boolean)=>{ticked=on?[...new Set([...ticked,i])].sort((a,b)=>a-b):ticked.filter(x=>x!==i)};
 let ready=$derived(!!place&&ticked.length>0&&!uploading&&!ticked.some(i=>problem(i)));
 let left=$derived(lines.filter((l,i)=>!l.tests?.length&&!ticked.includes(i)).length);
 const many=(n:number,one:string)=>`${n} ${one}${n===1?'':'s'}`;
 function send(){if(!ready)return;
  const rows=new Map(ticked.map(i=>[i,{id:'',placeId:place,weightMg:mgOf(i),before:beforeOf(i),given:given||today(),...(note.trim()?{note:note.trim()}:{}),...(photos.length?{images:[...photos]}:{})} as TouchTest]));
  try{localStorage.setItem(remember,JSON.stringify({place,before}))}catch{/* private mode */}
  const rest=left;give(rows);
  toast.success(`${many(rows.size,'product')} given to ${placeName(place)}`,{description:'Saved with the invoice.'});
  ticked=[];own={};each=undefined;note='';photos=[];
  // Nothing left to give: the window has done its work.
  if(!rest)open=false}
 async function addPhotos(e:Event){const input=e.currentTarget as HTMLInputElement,files=[...input.files??[]].slice(0,8-photos.length);if(!files.length||!store)return;uploading=true;error='';
  try{for(const f of files)photos=[...photos,await store.addImage(f,'touch')]}catch(err){error=(err as Error).message}finally{uploading=false;input.value=''}}
</script>

<Dialog.Root bind:open><Dialog.Content class="gap-5 sm:max-w-2xl">
 <Dialog.Header><Dialog.Title class="flex items-center gap-2 text-xl tracking-tight"><FlaskConical class="size-5"/>Give for touch</Dialog.Title><Dialog.Description>Tick the products, choose the place and give. Give the rest to another place after that.</Dialog.Description></Dialog.Header>
 <section class="grid gap-2.5" aria-label="Touch place">
  <h3 class="font-medium">Touch where</h3>
  <div class="flex max-h-36 flex-wrap gap-1.5 overflow-y-auto" role="radiogroup" aria-label="Touch place">
   {#each places as p (p.id)}<button type="button" role="radio" aria-checked={place===p.id} class={['press rounded-full border px-3.5 py-1.5 text-sm font-medium pointer-coarse:py-2',place===p.id?'border-primary bg-primary text-primary-foreground':'bg-background hover:bg-muted']} translate="no" onclick={()=>place=p.id}>{p.name}</button>{/each}
  </div>
  <div class="flex gap-2"><Input class="max-w-sm" aria-label="Find or add a touch place" placeholder={touchPlaces.open.length?'Find a place, or type a new name':'Name of the touch place'} maxlength={80} autocomplete="off" bind:value={find} onkeydown={e=>{if(e.key==='Enter'){e.preventDefault();if(isNew)void addPlace();else if(places.length)place=places[0].id}}}/>
   {#if isNew}<Button type="button" variant="outline" disabled={adding} onclick={addPlace}><Plus data-icon="inline-start"/>{adding?'Adding…':'Add place'}</Button>{/if}</div>
 </section>
 <section class="grid gap-2.5" aria-label="Weight of the samples">
  <h3 class="font-medium">Sample weight comes off</h3>
  <div class="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="Sample weight comes off">
   {#each ways as [value,name,about] (name)}
    <button type="button" role="radio" aria-checked={before===value} class={['press grid content-start gap-1 rounded-2xl border p-3.5 text-left',before===value?'border-primary ring-1 ring-primary':'hover:bg-muted']} onclick={()=>{before=value;for(const k in own)own[k].before=undefined}}><span class="flex items-center justify-between gap-2 font-medium">{name}{#if before===value}<Check class="size-4 text-primary"/>{/if}</span><span class="label">{about}</span></button>
   {/each}
  </div>
 </section>
 <section class="grid gap-2" aria-label="Products">
  <div class="flex flex-wrap items-end justify-between gap-2"><label class="flex items-center gap-2 font-medium"><Checkbox aria-label="Tick every product" checked={ticked.length===lines.length} indeterminate={ticked.length>0&&ticked.length<lines.length} onCheckedChange={v=>ticked=v?lines.map((_,i)=>i):[]}/>Products</label>
   {#if lines.length>1}<label class="flex items-center gap-2"><span class="label">Same weight for each (g)</span><Input class="h-8 w-24 text-right" type="number" inputmode="decimal" min="0" step="0.001" placeholder="0.000" bind:value={each}/></label>{/if}</div>
  <div class="grid gap-px overflow-hidden rounded-2xl border bg-border">
   {#each lines as l,i (i)}{const on=$derived(ticked.includes(i))}{const wrong=$derived(on?problem(i):'')}
    <div class={['grid grid-cols-[auto_minmax(0,1fr)] items-start gap-x-3 gap-y-2 p-3 transition-colors sm:grid-cols-[auto_minmax(0,1fr)_7rem_auto] sm:items-center',on?'bg-primary/5':'bg-card']}>
     <Checkbox class="mt-0.5 sm:mt-0" aria-label={`Tick ${l.description}`} checked={on} onCheckedChange={v=>tick(i,v)}/>
     <div class="min-w-0"><div class="truncate font-medium" translate="no">{l.label||l.description}</div><div class="label tabular-nums">{grams(l.netWeightMg)}{l.touchBps?` · ${percent(l.touchBps)}`:''}</div>
      {#if l.tests?.length}<div class="mt-1 flex flex-wrap gap-1">{#each l.tests as t,n (t.id||n)}<span class={['inline-flex items-center gap-1 rounded-full py-0.5 pl-2 text-[11px] font-medium tabular-nums',t.done?'bg-emerald-500/15 pr-2 text-emerald-700':'bg-amber-500/15 pr-1 text-amber-800']}><span translate="no">{placeName(t.placeId)}</span>{grams(t.weightMg)}{#if t.done}<Check class="size-3"/>{:else}<button type="button" class="grid size-5 place-items-center rounded-full hover:bg-amber-500/25" aria-label={`Take back what ${placeName(t.placeId)} was given`} title="Not given after all" onclick={()=>takeBack(i,n)}><X class="size-3"/></button>{/if}</span>{/each}</div>{/if}
     </div>
     <div class="col-start-2 flex items-center gap-2 sm:contents">
      <Input class="h-9 w-28 text-right sm:w-full" type="number" inputmode="decimal" min="0" step="0.001" aria-label={`Sample of ${l.description} in grams`} title="Weight of the sample in grams" placeholder={each?each.toFixed(3):'0.000 g'} value={own[i]?.weight} oninput={e=>{const v=e.currentTarget.valueAsNumber;own[i]={...own[i],weight:Number.isNaN(v)?undefined:v};if(!on)tick(i,true)}}/>
      <ToggleGroup.Root type="single" variant="outline" size="sm" aria-label={`Sample of ${l.description} comes off`} value={beforeOf(i)?'before':'after'} onValueChange={v=>{if(v){own[i]={...own[i],before:v==='before'};if(!on)tick(i,true)}}}><ToggleGroup.Item value="after" title="After Remove: only stock is less">After</ToggleGroup.Item><ToggleGroup.Item value="before" title="Before Remove: invoice and stock are less">Before</ToggleGroup.Item></ToggleGroup.Root>
     </div>
     {#if on}<p class={['col-start-2 text-xs tabular-nums sm:col-span-3',wrong?'text-destructive':'text-muted-foreground']}>{#if wrong}{wrong}{:else}{const a=$derived(after(i))}<span>Invoice</span> {grams(a.net)} · <span>{out?'Stock less':'Stock more'}</span> {grams(a.stock)}{/if}</p>{/if}
    </div>
   {/each}
  </div>
 </section>
 <section class="grid gap-2.5" aria-label="Date, photos and note">
  <div class="grid gap-3 sm:grid-cols-[11rem_minmax(0,1fr)]"><label class="field"><span class="label">Given on</span><Input type="date" max={today()} bind:value={given}/></label><label class="field"><span class="label">Note (optional)</span><Input maxlength={300} placeholder="e.g. slip number" bind:value={note}/></label></div>
  <div class="flex flex-wrap items-center gap-2">
   {#each photos as id (id)}<div class="relative size-16 overflow-hidden rounded-xl border"><img src={imageSrc(id,true)} alt="" class="size-full object-cover"/><button type="button" class="absolute top-0.5 right-0.5 grid size-5 place-items-center rounded-full bg-black/70 text-white" aria-label="Remove this photo" onclick={()=>photos=photos.filter(x=>x!==id)}><X class="size-3"/></button></div>{/each}
   {#if photos.length<8&&store}<label class={['press grid size-16 cursor-pointer place-items-center rounded-xl border border-dashed text-muted-foreground hover:bg-muted',uploading&&'pointer-events-none opacity-60']} title="Photos of the samples or of the slip"><ImagePlus class="size-5"/><span class="sr-only">Add photos</span><input class="sr-only" type="file" accept="image/jpeg,image/png,image/webp" multiple onchange={addPhotos}/></label>{/if}
   <span class="label">{#if uploading}Adding the photos…{:else}Photos of the samples or the slip{/if}</span>
  </div>
 </section>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 <Dialog.Footer class="items-center"><Button type="button" variant="ghost" onclick={()=>open=false}>Done</Button><Button type="button" disabled={!ready} onclick={send}><FlaskConical data-icon="inline-start"/>{ticked.length?`Give ${many(ticked.length,'product')}`:'Give'}</Button></Dialog.Footer>
</Dialog.Content></Dialog.Root>
