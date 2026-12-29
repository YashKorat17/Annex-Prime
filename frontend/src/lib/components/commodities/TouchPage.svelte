<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowRight, Check, ChevronDown, CircleCheck, FlaskConical, ImagePlus, MapPin, Pencil, Plus, Search, Trash2, TriangleAlert, Undo2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Empty from '$lib/components/ui/empty';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { heldFor } from '$lib/held';
 import { viewImages } from '$lib/imageview.svelte';
 import { go, pageMemory, route } from '$lib/router.svelte';
 import { deletePlace, keepPlaces, listTouch, placeName, savePlace, saveTouches, touchPicks, touchPlaces, type TouchAnswer, type TouchBill, type TouchLine, type TouchList, type TouchPick, type TouchPlace } from '$lib/touch.svelte';
 import { dateLabel, grams, imageSrc, invoiceTypes, percent, today, type TouchTest } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // /touch (Sales → Pending touch, the API's touch.rs): the samples of invoices' products that are out at touch places, and those that came
 // back. A touch typed here goes on its invoice, and with it on the balance, the stock and the rack; an invoice saved after touch is
 // confirmed by the last one. A place's slip often has many products of many invoices, so any number of touches are typed, Enter by Enter,
 // and saved at once; an invoice that refuses is told of and does not hold up the others.
 // ?invoice=<id> shows one invoice's samples only (its page leads here).
 let {store,writable}:{store:WorkspaceStore;writable:boolean}=$props();
 type State='waiting'|'done';type Kept={tab:State;q:string;place:string};
 interface Row{bill:TouchBill;line:TouchLine;test:TouchTest}
 // The page is drawn afresh when the metal or the company changes. Come back to, it stands as it was left.
 const metal=untrack(()=>store.metal),memory=pageMemory<Kept>('touch'),was=memory.was,held=untrack(()=>heldFor(store)),key=(s:State)=>`touch/${metal}/${s}`;
 let tab=$state<State>(was?.tab??'waiting');let q=$state(was?.q??'');let place=$state(was?.place??'');
 $effect(()=>memory.keep({tab,q,place}));
 let lists=$state.raw<Partial<Record<State,TouchList>>>({waiting:held.get(key('waiting')),done:held.get(key('done'))});
 let failed=$state('');let busy=$state(false);let loadingMore=$state(false);
 const asked:Record<State,number>={waiting:0,done:0};
 async function load(s:State){const n=++asked[s];
  try{const r=await listTouch(s,metal);if(n!==asked[s])return;keepPlaces(r.places);lists={...lists,[s]:r};held.set(key(s),r);failed=''}
  catch(e){if(n===asked[s])failed=(e as Error).message}}
 // The figures at the top are of the samples that wait, whichever list is open.
 const loadAll=()=>Promise.all(tab==='done'?[load('done'),load('waiting')]:[load('waiting')]);
 // Another tab or person entered a touch, changed an invoice or a place: the list reads again.
 $effect(()=>{void store.changes.records;void store.changes.touch;void tab;untrack(()=>void loadAll())});
 async function showMore(){const now=lists.done;if(!now?.next||loadingMore)return;loadingMore=true;
  try{const r=await listTouch('done',metal,now.next);if(lists.done===now)lists={...lists,done:{...r,bills:[...now.bills,...r.bills.filter(b=>!now.bills.some(x=>x.id===b.id))]}}}catch(e){toast.error((e as Error).message)}finally{loadingMore=false}}

 let only=$derived(route.query.get('invoice')??'');
 let list=$derived(lists[tab]);
 let words=$derived(q.trim().toLowerCase().split(/\s+/).filter(Boolean));
 const fits=({bill,line,test}:Row)=>{if(place&&test.placeId!==place)return false;if(!words.length)return true;
  const text=`${bill.code} ${bill.customerName} ${line.description} ${line.rackName} ${placeName(test.placeId)} ${test.note??''}`.toLowerCase();return words.every(w=>text.includes(w))};
 const rowsOf=(b:TouchBill,done:boolean):Row[]=>b.lines.flatMap(line=>line.tests.filter(t=>!!t.done===done).map(test=>({bill:b,line,test})));
 let bills=$derived((list?.bills??[]).filter(b=>!only||b.id===only).map(bill=>({bill,rows:rowsOf(bill,tab==='done').filter(fits)})).filter(x=>x.rows.length));
 let out=$derived((lists.waiting?.bills??[]).flatMap(b=>rowsOf(b,false)));
 let outMg=$derived(out.reduce((s,x)=>s+x.test.weightMg,0));
 const daysOut=(t:TouchTest)=>Math.max(0,Math.round((Date.parse(today())-Date.parse(t.given))/86_400_000));
 let longest=$derived(out.reduce((s,x)=>Math.max(s,daysOut(x.test)),0));
 const inPlace=(id:string)=>out.filter(x=>x.test.placeId===id).length;
 let placesOut=$derived(touchPlaces.all.filter(p=>inPlace(p.id)>0||p.id===place));
 const many=(n:number,one:string)=>`${n} ${one}${n===1?'':'s'}`;
 const ago=(n:number)=>n===0?'Today':n===1?'1 day':`${n} days`;

 // What is typed, by the sample's ID: its touch in percent, and where opened, the day it came and a note.
 let typed=$state<Record<string,number|undefined>>({});let extra=$state<Record<string,{done:string;note:string}>>({});
 let pick=$state<TouchPick>('avg');let now=$state(false);
 let entered=$derived(out.flatMap(row=>{const v=typed[row.test.id];return v?[{row,bps:Math.round(v*100)}]:[]}));
 // A product given to several places takes one touch of theirs, once all have answered or, when asked to, from those that have.
 let several=$derived(entered.some(x=>x.row.line.tests.length>1));
 let half=$derived(entered.some(x=>x.row.line.tests.some(t=>!t.done&&!typed[t.id])));
 let told=$state.raw<{confirmed:string[];words:string[];failed:{code:string;error:string}[]}|null>(null);
 const codeOf=(id:string)=>[...lists.waiting?.bills??[],...lists.done?.bills??[]].find(b=>b.id===id)?.code??'Invoice';
 // Sends answers and shows what came of them. The invoices, their stock and their parties changed, so the workspace reads them again.
 async function send(rows:TouchAnswer[],quietly=false){if(busy)return false;busy=true;
  try{const r=await saveTouches(rows,pick,now&&half),bad=r.data.failed;
   if(!quietly){toast.success(r.message);told=r.data.confirmed.length||r.data.words.length||bad.length?{confirmed:r.data.confirmed,words:r.data.words,failed:bad.map(f=>({code:codeOf(f.invoiceId),error:f.error}))}:null}
   for(const x of rows)if(x.touchBps!==undefined&&!bad.some(f=>f.invoiceId===x.invoiceId)){delete typed[x.testId];delete extra[x.testId]}
   void store.refresh();await loadAll();return true}
  catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 async function saveAll(){const wrong=entered.find(x=>x.bps<1||x.bps>10000);if(wrong){toast.error(`The touch of ${wrong.row.line.description} is between 0.01 and 100%.`);return}
  if(!entered.length)return;
  if(await send(entered.map(({row,bps})=>{const x=extra[row.test.id];return {invoiceId:row.bill.id,testId:row.test.id,touchBps:bps,...(x?.done?{done:x.done}:{}),...(x&&x.note.trim()!==(row.test.note??'')?{note:x.note.trim()}:{})}})))now=false}
 // Enter goes to the next product's touch, and from the last one to Save.
 function next(e:KeyboardEvent){if(e.key!=='Enter')return;e.preventDefault();const boxes=[...document.querySelectorAll<HTMLInputElement>('input[data-touch]')],to=boxes[boxes.indexOf(e.currentTarget as HTMLInputElement)+1];if(to){to.focus();to.select()}else document.getElementById('touch-save')?.focus()}
 function open(row:Row){const id=row.test.id;if(extra[id])delete extra[id];else extra[id]={done:today(),note:row.test.note??''}}
 // Asked before it is done: closing a sample no touch will come for, and taking an answer back.
 let ask=$state.raw<{title:string;text:string;yes:string;row:TouchAnswer}|null>(null);
 const askClose=({bill,line,test}:Row)=>{ask={title:'Close without a touch?',text:line.touchBps?`${line.description} keeps the touch it has on ${bill.code}: ${percent(line.touchBps)}.`:`${line.description} has no touch on ${bill.code} yet, so type one there before the invoice is confirmed.`,yes:'Close it',row:{invoiceId:bill.id,testId:test.id,touchBps:0}}};
 const askUndo=({bill,line,test}:Row)=>{const back=test.wasBps??0;ask={title:'Take this touch back?',text:back>0&&back!==line.touchBps?`${line.description} goes back to ${percent(back)} on ${bill.code}, in stock and on its rack, and its sample waits again.`:`The sample of ${line.description} on ${bill.code} waits again.`,yes:'Take it back',row:{invoiceId:bill.id,testId:test.id,undo:true}}};
 async function doAsked(){const a=ask;if(a&&await send([a.row]))ask=null}
 let uploading=$state('');
 async function addPhotos(row:Row,e:Event){const input=e.currentTarget as HTMLInputElement,had=row.test.images??[],files=[...input.files??[]].slice(0,8-had.length);if(!files.length)return;uploading=row.test.id;
  try{const ids:string[]=[];for(const f of files)ids.push(await store.addImage(f,'touch'));if(await send([{invoiceId:row.bill.id,testId:row.test.id,images:[...had,...ids]}],true))toast.success(ids.length===1?'Photo added':`${ids.length} photos added`)}
  catch(err){toast.error((err as Error).message)}finally{uploading='';input.value=''}}

 // The places: added, renamed and taken off the list here.
 let placesOpen=$state(false);let newPlace=$state('');let naming=$state('');let newName=$state('');let placeBusy=$state(false);
 async function change(run:()=>Promise<{message:string}>){if(placeBusy)return;placeBusy=true;try{toast.success((await run()).message);newPlace='';naming=''}catch(e){toast.error((e as Error).message)}finally{placeBusy=false}}
 const rename=(p:TouchPlace)=>{naming=p.id;newName=p.name};
</script>

{#snippet photos(row:Row)}{const ids=$derived(row.test.images??[])}
 {#each ids as id,i}<button type="button" class="size-9 shrink-0 cursor-zoom-in overflow-hidden rounded-lg border" aria-label={`Photo ${i+1} full size`} onclick={()=>viewImages(ids,i,row.line.description)}><img src={imageSrc(id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/></button>{/each}
 {#if writable&&ids.length<8}<label class={['press grid size-9 shrink-0 cursor-pointer place-items-center rounded-lg border border-dashed text-muted-foreground hover:bg-muted',uploading===row.test.id&&'animate-pulse']} title="Add a photo of the sample or of the slip"><ImagePlus class="size-4"/><span class="sr-only">Add a photo</span><input class="sr-only" type="file" accept="image/jpeg,image/png,image/webp" multiple disabled={!!uploading||busy} onchange={e=>addPhotos(row,e)}/></label>{/if}
{/snippet}

<div class="grid gap-5">
 <header class="flex flex-wrap items-end justify-between gap-x-6 gap-y-3">
  <div class="rise min-w-0"><h2 class="text-3xl font-semibold tracking-tight md:text-4xl">Pending touch</h2><p class="mt-1 max-w-xl text-base text-muted-foreground">Type a touch when it comes. The invoice, the stock and the rack take it by themselves.</p></div>
  <Button variant="outline" onclick={()=>placesOpen=true}><MapPin data-icon="inline-start"/>Touch places</Button>
 </header>

 <dl class="grid grid-cols-3 gap-2 sm:gap-3">
  {#each [['Samples out',lists.waiting?String(out.length):'–'],['Weight out',lists.waiting?grams(outMg):'–'],['Longest out',lists.waiting?(out.length?ago(longest):'–'):'–']] as [name,value],n (name)}
   <div class="rise surface min-w-0 p-3.5 sm:p-5" style:--n={n+1}><dt class="label sm:text-sm">{name}</dt><dd class="mt-0.5 truncate text-xl font-semibold tracking-tight tabular-nums sm:text-3xl">{value}</dd></div>
  {/each}
 </dl>

 {#if told}<section class="come surface grid gap-2 p-4" role="status" aria-label="What was saved">
  <div class="flex items-start justify-between gap-3"><h3 class="font-semibold">What happened</h3><Button variant="ghost" size="icon-sm" aria-label="Close" onclick={()=>told=null}><X/></Button></div>
  {#if told.confirmed.length}<p class="flex items-start gap-2 text-sm"><CircleCheck class="mt-0.5 size-4 shrink-0 text-emerald-600"/><span><span>Confirmed after touch</span>: <span translate="no">{told.confirmed.join(', ')}</span></span></p>{/if}
  {#each told.words as w}<p class="flex items-start gap-2 text-sm"><ArrowRight class="mt-0.5 size-4 shrink-0 text-muted-foreground"/>{w}</p>{/each}
  {#each told.failed as f}<p class="flex items-start gap-2 text-sm text-destructive"><TriangleAlert class="mt-0.5 size-4 shrink-0"/><span><span class="font-medium" translate="no">{f.code}</span>: {f.error}</span></p>{/each}
 </section>{/if}

 <div class="flex flex-wrap items-center gap-3">
  <Tabs.Root bind:value={tab}><Tabs.List><Tabs.Trigger value="waiting">Waiting</Tabs.Trigger><Tabs.Trigger value="done">Came back</Tabs.Trigger></Tabs.List></Tabs.Root>
  <div class="relative min-w-48 flex-1 sm:max-w-sm"><Search class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"/><Input class="rounded-full pl-9" type="search" aria-label="Search samples" placeholder="Product, party, invoice or place" bind:value={q}/></div>
  {#if only}<Button variant="secondary" size="sm" onclick={()=>go('/touch',true)}><span translate="no">{codeOf(only)}</span> only<X data-icon="inline-end"/></Button>{/if}
 </div>
 {#if placesOut.length>1||place}<div class="no-scrollbar -mx-3 flex gap-1.5 overflow-x-auto px-3 sm:mx-0 sm:flex-wrap sm:px-0" role="radiogroup" aria-label="Touch place">
  {#each [{id:'',name:'All places'},...placesOut] as p (p.id)}<button type="button" role="radio" aria-checked={place===p.id} class={['press inline-flex shrink-0 items-center gap-1.5 rounded-full px-3.5 py-1.5 text-sm font-medium pointer-coarse:py-2',place===p.id?'bg-foreground text-background':'bg-secondary text-secondary-foreground hover:bg-accent']} onclick={()=>place=p.id}><span translate={p.id?'no':undefined}>{p.name}</span>{#if tab==='waiting'}<span class="tabular-nums opacity-60">{p.id?inPlace(p.id):out.length}</span>{/if}</button>{/each}
 </div>{/if}

 {#if failed&&!list}<div class="surface grid justify-items-center gap-3 p-8 text-center"><p>{failed}</p><Button variant="outline" onclick={()=>load(tab)}>Try again</Button></div>
 {:else if !list}<div class="grid gap-3" aria-busy="true">{#each [1,2,3] as n (n)}<Skeleton class="h-32 rounded-2xl"/>{/each}</div>
 {:else}
  {#each bills as {bill,rows},n (bill.id)}
   <section class="rise surface overflow-hidden" style:--n={Math.min(n,8)} aria-label={bill.code}>
    <header class="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 pt-3.5 pb-2.5 sm:px-5">
     <a class="font-semibold hover:underline" href={`/invoices/${bill.id}`} translate="no">{bill.code}</a><span class="min-w-0 truncate" translate="no">{bill.customerName}</span><span class="label">{invoiceTypes[bill.type]??'Sales'} · {dateLabel(bill.date)}</span>
     <span class={['ml-auto rounded-full px-2.5 py-0.5 text-xs font-medium',bill.afterTouch?'bg-blue-500/12 text-blue-700':bill.status==='draft'?'bg-secondary text-secondary-foreground':'bg-emerald-500/15 text-emerald-700']}>{bill.afterTouch?'Confirms after touch':bill.status==='draft'?'Pending':'Confirmed'}</span>
    </header>
    <ul>{#each rows as row (row.test.id)}{const {line,test}=$derived(row)}{const others=$derived(line.tests.filter(t=>t.id!==test.id))}
     <li class="grid gap-x-5 gap-y-2.5 border-t px-4 py-3.5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center sm:px-5">
      <div class="grid min-w-0 gap-1.5">
       <div class="flex flex-wrap items-baseline gap-x-2"><span class="min-w-0 truncate text-base font-medium" translate="no">{line.description}</span><span class="label tabular-nums">{grams(line.netWeightMg)}</span>{#if line.touchBps}<span class="label tabular-nums">{percent(line.touchBps)}</span>{:else}<span class="text-xs font-medium text-amber-800">No touch yet</span>{/if}{#if line.rackName}<span class="label" translate="no">{line.rackName}</span>{/if}</div>
       <div class="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-sm">
        <span class="inline-flex items-center gap-1.5 font-medium"><FlaskConical class="size-3.5 text-muted-foreground"/><span translate="no">{placeName(test.placeId)}</span></span>
        <span class="label tabular-nums">{grams(test.weightMg)}</span><span class="label">{test.before?'Before Remove':'After Remove'}</span>
        <span class={['text-xs',!test.done&&daysOut(test)>=7?'font-medium text-amber-800':'text-muted-foreground']}>{test.done?dateLabel(test.done):ago(daysOut(test))}</span>
        {#if test.note}<span class="label italic">{test.note}</span>{/if}
       </div>
       {#if others.length}<div class="flex flex-wrap items-center gap-1.5">{#each others as t (t.id)}<span class={['inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium tabular-nums',t.done?'bg-emerald-500/15 text-emerald-700':'bg-amber-500/15 text-amber-800']}><span translate="no">{placeName(t.placeId)}</span><span>{!t.done?'Waiting':t.touchBps?percent(t.touchBps):'No touch'}</span></span>{/each}</div>{/if}
      </div>
      <div class="flex flex-wrap items-center gap-2 sm:justify-end">
       {@render photos(row)}
       {#if tab==='waiting'}
        {#if writable}<Button variant="ghost" size="icon-sm" aria-expanded={!!extra[test.id]} aria-label="Date, note and more" title="Date, note and more" onclick={()=>open(row)}><ChevronDown class={['transition-transform',extra[test.id]&&'rotate-180']}/></Button>
         <label class="relative ml-auto w-32 sm:ml-0"><span class="sr-only">Touch of {line.description} in percent</span><Input data-touch class="h-11 rounded-xl pr-8 text-right text-lg font-semibold tabular-nums" type="number" inputmode="decimal" min="0.01" max="100" step="0.01" placeholder="0.00" enterkeyhint="next" bind:value={typed[test.id]} onkeydown={next}/><span class="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-muted-foreground">%</span></label>{/if}
       {:else}
        <span class="ml-auto text-right sm:ml-0"><span class={['block text-xl font-semibold tabular-nums',test.touchBps?'text-emerald-700':'text-muted-foreground']}>{test.touchBps?percent(test.touchBps):'No touch'}</span>{#if test.wasBps&&test.touchBps}<span class="label tabular-nums">{#if test.wasBps>0}<span>Was</span> {percent(test.wasBps)}{:else}<span>Had no touch</span>{/if}</span>{/if}</span>
        {#if writable}<Button variant="ghost" size="icon-sm" aria-label="Take this touch back" title="Take this touch back" disabled={busy} onclick={()=>askUndo(row)}><Undo2/></Button>{/if}
       {/if}
      </div>
      {#if tab==='waiting'&&extra[test.id]}<div class="come grid gap-3 rounded-xl bg-muted p-3 sm:col-span-2 sm:grid-cols-[11rem_minmax(0,1fr)_auto] sm:items-end">
       <label class="field"><span class="label">Came on</span><Input type="date" min={test.given} max={today()} bind:value={extra[test.id].done}/></label>
       <label class="field"><span class="label">Note</span><Input maxlength={300} placeholder="e.g. slip number" bind:value={extra[test.id].note}/></label>
       <Button variant="outline" disabled={busy} onclick={()=>askClose(row)}>No touch will come</Button>
      </div>{/if}
     </li>{/each}</ul>
   </section>
  {:else}
   <Empty.Root class="surface rise py-14"><Empty.Header><Empty.Media variant="icon"><FlaskConical/></Empty.Media><Empty.Title class="text-xl">{q||place||only?'No sample matches':tab==='waiting'?'Nothing is out for touch':'No touch has come yet'}</Empty.Title><Empty.Description>{q||place||only?'Clear the search or choose all places.':'On an invoice, tick its products and press Give for touch. They wait here until the touch comes.'}</Empty.Description></Empty.Header>
    <Empty.Content>{#if q||place||only}<Button variant="outline" onclick={()=>{q='';place='';if(only)go('/touch',true)}}>Show all</Button>{:else if writable&&tab==='waiting'}<Button href="/invoices/new"><Plus data-icon="inline-start"/>New invoice</Button>{/if}</Empty.Content></Empty.Root>
  {/each}
  {#if tab==='done'&&list.next}<Button variant="outline" class="justify-self-center" disabled={loadingMore} onclick={showMore}>{loadingMore?'Loading…':'Show more'}</Button>{/if}
 {/if}

 {#if entered.length}<div class="bar-up sticky bottom-[calc(var(--tabbar-h)+0.75rem)] z-20 flex flex-wrap items-center gap-x-4 gap-y-2.5 rounded-2xl border bg-background/85 p-3 pl-4 shadow-xl backdrop-blur-xl lg:bottom-4" role="group" aria-label="Save the touches">
  <span class="font-semibold tabular-nums">{entered.length} {entered.length===1?'touch':'touches'}</span>
  {#if several}<label class="flex items-center gap-2 text-sm"><span class="text-muted-foreground">Several places</span><NativeSelect size="sm" aria-label="Which touch a product given to several places takes" bind:value={pick}>{#each touchPicks as [v,name] (v)}<option value={v}>{name}</option>{/each}</NativeSelect></label>{/if}
  {#if half}<label class="flex items-center gap-2 text-sm"><Checkbox bind:checked={now}/>Do not wait for the other places</label>{/if}
  <Button id="touch-save" class="ml-auto" disabled={busy} onclick={saveAll}><Check data-icon="inline-start"/>{busy?'Saving…':'Save touch'}</Button>
 </div>{/if}
</div>

<Dialog.Root open={!!ask} onOpenChange={v=>{if(!v)ask=null}}><Dialog.Content class="sm:max-w-sm">{#if ask}<Dialog.Header><Dialog.Title>{ask.title}</Dialog.Title><Dialog.Description>{ask.text}</Dialog.Description></Dialog.Header>
 <Dialog.Footer><Button variant="ghost" onclick={()=>ask=null}>Cancel</Button><Button disabled={busy} onclick={doAsked}>{ask.yes}</Button></Dialog.Footer>{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={placesOpen}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Touch places</Dialog.Title><Dialog.Description>Where you give samples to find their touch.</Dialog.Description></Dialog.Header>
 {#if writable}<form class="flex gap-2" onsubmit={e=>{e.preventDefault();if(newPlace.trim())void change(()=>savePlace(newPlace))}}><Input aria-label="New touch place" placeholder="Name of the place" maxlength={80} autocomplete="off" bind:value={newPlace}/><Button type="submit" disabled={placeBusy||!newPlace.trim()}><Plus data-icon="inline-start"/>Add</Button></form>{/if}
 <ul class="grid max-h-[50vh] gap-px overflow-y-auto rounded-2xl border bg-border">{#each touchPlaces.open as p (p.id)}<li class="flex min-h-12 items-center gap-2 bg-card py-1.5 pr-1.5 pl-3.5">
  {#if naming===p.id}<form class="flex flex-1 gap-2" onsubmit={e=>{e.preventDefault();if(newName.trim())void change(()=>savePlace(newName,p.id))}}><Input class="h-9" aria-label="New name" maxlength={80} bind:value={newName}/><Button type="submit" size="icon" aria-label="Save the name" disabled={placeBusy}><Check/></Button></form>
  {:else}<span class="min-w-0 flex-1 truncate font-medium" translate="no">{p.name}</span>{#if inPlace(p.id)}<span class="label tabular-nums">{many(inPlace(p.id),'sample')}</span>{/if}
   {#if writable}<Button variant="ghost" size="icon-sm" aria-label={`Rename ${p.name}`} title="Rename" onclick={()=>rename(p)}><Pencil/></Button><Button variant="ghost" size="icon-sm" aria-label={`Delete ${p.name}`} title="Delete" disabled={placeBusy} onclick={()=>change(()=>deletePlace(p))}><Trash2/></Button>{/if}{/if}
 </li>{:else}<li class="label bg-card px-3.5 py-6 text-center">No places yet.</li>{/each}</ul>
</Dialog.Content></Dialog.Root>
