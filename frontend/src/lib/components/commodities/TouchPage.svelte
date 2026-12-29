<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowRight, Check, ChevronDown, CircleCheck, FlaskConical, ImagePlus, MapPin, Pencil, Phone, Plus, Search, Trash2, TriangleAlert, Undo2, X } from '@lucide/svelte';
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
 import { answered, callPlace, deletePlace, keepPlaces, keepsStock, keptAt, listTouch, placeName, points, pointsOf, removePiece, saveTouches, touchPicks, touchPlaces, type TouchAnswer, type TouchBill, type TouchLine, type TouchList, type TouchPick, type TouchPlace } from '$lib/touch.svelte';
 import { dateLabel, grams, imageSrc, invoiceTypes, percent, today, type TouchTest } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import TouchAdd from './TouchAdd.svelte';
 import TouchPlaceForm from './TouchPlaceForm.svelte';
 // /purity (Sales → Purity Counter, the API's touch.rs): the samples of invoices' products that are out at purity places, and those that came
 // back; and pieces given for purity that are on no invoice (Add sample). A purity typed here goes on its invoice, and with it on the balance,
 // the stock and the rack; an invoice saved after purity is confirmed by the last one. A place's slip often has many products of many invoices,
 // so any number of purities are typed, Enter by Enter, and saved at once; an invoice that refuses is told of and does not hold up the others.
 // Goods that come in have two purities: what the invoice bills them at, and what stock keeps them at, some points above or below it.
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
 async function showMore(){const now=lists.done;if(!(now?.next||now?.nextOwn)||loadingMore)return;loadingMore=true;const more=(had:TouchBill[],got:TouchBill[])=>[...had,...got.filter(b=>!had.some(x=>x.id===b.id))];
  try{const r=await listTouch('done',metal,now.next||'-',now.nextOwn||'-');if(lists.done===now)lists={...lists,done:{...r,bills:more(now.bills,r.bills),own:more(now.own,r.own)}}}catch(e){toast.error((e as Error).message)}finally{loadingMore=false}}

 let only=$derived(route.query.get('invoice')??'');
 let list=$derived(lists[tab]);
 let words=$derived(q.trim().toLowerCase().split(/\s+/).filter(Boolean));
 const fits=({bill,line,test}:Row)=>{if(place&&test.placeId!==place)return false;if(!words.length)return true;
  const text=`${bill.code} ${bill.customerName} ${line.description} ${line.rackName} ${placeName(test.placeId)} ${test.note??''}`.toLowerCase();return words.every(w=>text.includes(w))};
 const rowsOf=(b:TouchBill,done:boolean):Row[]=>b.lines.flatMap(line=>line.tests.filter(t=>!!t.done===done).map(test=>({bill:b,line,test})));
 let bills=$derived((list?.bills??[]).filter(b=>!only||b.id===only).map(bill=>({bill,rows:rowsOf(bill,tab==='done').filter(fits)})).filter(x=>x.rows.length));
 let own=$derived(only?[]:(list?.own??[]).flatMap(b=>rowsOf(b,tab==='done')).filter(fits));
 let out=$derived([...lists.waiting?.own??[],...lists.waiting?.bills??[]].flatMap(b=>rowsOf(b,false)));
 let outMg=$derived(out.reduce((s,x)=>s+x.test.weightMg,0));
 const daysOut=(t:TouchTest)=>Math.max(0,Math.round((Date.parse(today())-Date.parse(t.given))/86_400_000));
 let longest=$derived(out.reduce((s,x)=>Math.max(s,daysOut(x.test)),0));
 const inPlace=(id:string)=>out.filter(x=>x.test.placeId===id).length;
 let placesOut=$derived(touchPlaces.all.filter(p=>inPlace(p.id)>0||p.id===place));
 const many=(n:number,one:string)=>`${n} ${one}${n===1?'':'s'}`;
 const ago=(n:number)=>n===0?'Today':n===1?'1 day':`${n} days`;

 // What is typed, by the sample's ID: its purity in percent, and where opened, the day it came and a note.
 let typed=$state<Record<string,number|undefined>>({});let extra=$state<Record<string,{done:string;note:string}>>({});
 let pick=$state<TouchPick>('avg');let now=$state(false);
 const bps=(v?:number|null)=>Math.round((v||0)*100);
 let entered=$derived(out.flatMap(row=>{const v=typed[row.test.id];return v?[{row,bps:bps(v)}]:[]}));
 // A product given to several places takes one purity of theirs, once all have answered or, when asked to, from those that have.
 let several=$derived(entered.some(x=>x.row.line.tests.length>1));
 let half=$derived(entered.some(x=>x.row.line.tests.some(t=>!t.done&&!typed[t.id])));
 // The purity a product takes with what is typed now; 0 while a place is still waited for.
 const foundOf=(l:TouchLine)=>answered(l.tests.map(t=>bps(typed[t.id])||(t.done?t.touchBps??0:undefined)),pick,(now&&half)||l.tests.some(t=>!!t.wasBps),bps(typed[l.tests.findLast(t=>typed[t.id])?.id??'']));
 // The purity stock keeps a product at, where another one was typed for it, by its line (null: its box is empty while it is typed in). Else
 // it follows the purity by the product's points. A product given to several places has one box, on the last of its rows.
 let stockTyped=$state<Record<string,number|null>>({});
 const lineKey=(b:TouchBill,l:TouchLine)=>`${b.id}/${l.at}`;
 const stockOf=(b:TouchBill,l:TouchLine)=>{const found=foundOf(l);return found?bps(stockTyped[lineKey(b,l)])||keptAt(l,found):0};
 const stockShown=(b:TouchBill,l:TouchLine)=>{const at=stockOf(b,l);return stockTyped[lineKey(b,l)]===null||!at?undefined:at/100};
 const hasStockBox=(row:Row,rows:Row[])=>keepsStock(row.bill,row.line)&&rows.findLast(x=>x.bill===row.bill&&x.line===row.line)===row;
 let told=$state.raw<{confirmed:string[];words:string[];failed:{code:string;error:string}[]}|null>(null);
 const codeOf=(id:string)=>{const b=[lists.waiting,lists.done].flatMap(l=>[...l?.bills??[],...l?.own??[]]).find(b=>b.id===id);return (b?.own?b.lines[0]?.description:b?.code)??'Invoice'};
 // Sends answers and shows what came of them. The invoices, their stock and their parties changed, so the workspace reads them again.
 async function send(rows:TouchAnswer[],quietly=false){if(busy)return false;busy=true;
  try{const r=await saveTouches(rows,pick,now&&half),bad=r.data.failed;
   if(!quietly){toast.success(r.message);told=r.data.confirmed.length||r.data.words.length||bad.length?{confirmed:r.data.confirmed,words:r.data.words,failed:bad.map(f=>({code:codeOf(f.invoiceId),error:f.error}))}:null}
   for(const x of rows)if(x.touchBps!==undefined&&!bad.some(f=>f.invoiceId===(x.invoiceId||x.testId))){delete typed[x.testId];delete extra[x.testId]}
   for(const k in stockTyped)if(!entered.some(x=>lineKey(x.row.bill,x.row.line)===k))delete stockTyped[k];
   void store.refresh();await loadAll();return true}
  catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 // A piece on no invoice is told apart by its blank invoice.
 const answerTo=({bill,test}:Row):TouchAnswer=>({invoiceId:bill.own?'':bill.id,testId:test.id});
 async function saveAll(){if(!entered.length)return;const rows:TouchAnswer[]=[];
  for(const {row,bps:found} of entered){const {bill,line,test}=row,x=extra[test.id],stock=keepsStock(bill,line)?stockOf(bill,line):0;
   if([found,stock||1].some(v=>v<1||v>10000)){toast.error(`${line.description}: a purity is between 0.01 and 100%.`);return}
   rows.push({...answerTo(row),touchBps:found,...(stock?{stockBps:stock}:{}),...(x?.done?{done:x.done}:{}),...(x&&x.note.trim()!==(test.note??'')?{note:x.note.trim()}:{})})}
  if(await send(rows))now=false}
 // Enter goes to the next product's purity, also from the box of its stock (Tab goes there), and from the last one to Save.
 function next(e:KeyboardEvent){if(e.key!=='Enter')return;e.preventDefault();const at=e.currentTarget as HTMLElement,to=[...document.querySelectorAll<HTMLInputElement>('input[data-touch]')].find(x=>at.compareDocumentPosition(x)&Node.DOCUMENT_POSITION_FOLLOWING);if(to){to.focus();to.select()}else document.getElementById('touch-save')?.focus()}
 function open(row:Row){const id=row.test.id;if(extra[id])delete extra[id];else extra[id]={done:today(),note:row.test.note??''}}
 // Asked before it is done: closing a sample no purity will come for, taking an answer back, and taking a piece off this page.
 let ask=$state.raw<{title:string;text:string;yes:string;run:()=>Promise<boolean>}|null>(null);
 const askClose=(row:Row)=>{const {bill,line}=row;ask={title:'Close without a purity?',yes:'Close it',run:()=>send([{...answerTo(row),touchBps:0}]),
  text:bill.own?line.productId?`${line.description} stays in stock at ${percent(line.touchBps)}.`:`${line.description} is kept here without a purity.`:line.touchBps?`${line.description} keeps the purity it has on ${bill.code}: ${percent(line.touchBps)}.`:`${line.description} has no purity on ${bill.code} yet, so type one there before the invoice is confirmed.`}};
 const askUndo=(row:Row)=>{const {bill,line,test}=row,back=test.wasBps??0,moves=back>0&&(back!==line.touchBps||!!line.stockTouchBps);ask={title:'Take this purity back?',yes:'Take it back',run:()=>send([{...answerTo(row),undo:true}]),
  text:bill.own?moves?`${line.description} goes back to ${percent(back)} in stock and on its rack, and its sample waits again.`:`The sample of ${line.description} waits again.`:moves?`${line.description} goes back to ${percent(back)} on ${bill.code}, in stock and on its rack, and its sample waits again.`:`The sample of ${line.description} on ${bill.code} waits again.`}};
 const askRemove=({bill,line,test}:Row)=>{ask={title:'Remove this sample?',yes:'Remove it',text:line.productId&&test.weightMg?`${grams(test.weightMg)} of ${line.description} goes back into stock.`:`${line.description} is taken off this page.`,
  run:async()=>{busy=true;try{toast.success((await removePiece(bill.id)).message);void store.refresh();await loadAll();return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}}};
 async function doAsked(){const a=ask;if(a&&!busy&&await a.run())ask=null}
 let uploading=$state('');
 async function addPhotos(row:Row,e:Event){const input=e.currentTarget as HTMLInputElement,had=row.test.images??[],files=[...input.files??[]].slice(0,8-had.length);if(!files.length)return;uploading=row.test.id;
  try{const ids:string[]=[];for(const f of files)ids.push(await store.addImage(f,'touch'));if(await send([{...answerTo(row),images:[...had,...ids]}],true))toast.success(ids.length===1?'Photo added':`${ids.length} photos added`)}
  catch(err){toast.error((err as Error).message)}finally{uploading='';input.value=''}}

 let addOpen=$state(false);
 // The places: added, changed and taken off the list here. changing: the place whose form is open, 'new' for one that is added.
 let placesOpen=$state(false);let changing=$state('');let placeBusy=$state(false);
 async function dropPlace(p:TouchPlace){if(placeBusy)return;placeBusy=true;try{toast.success((await deletePlace(p)).message)}catch(e){toast.error((e as Error).message)}finally{placeBusy=false}}
</script>

{#snippet photos(row:Row)}{const ids=$derived(row.test.images??[])}
 {#each ids as id,i}<button type="button" class="size-9 shrink-0 cursor-zoom-in overflow-hidden rounded-md border" aria-label={`Photo ${i+1} full size`} onclick={()=>viewImages(ids,i,row.line.description)}><img src={imageSrc(id,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/></button>{/each}
 {#if writable&&ids.length<8}<label class={['press grid size-9 shrink-0 cursor-pointer place-items-center rounded-md border border-dashed text-muted-foreground hover:bg-muted',uploading===row.test.id&&'animate-pulse']} title="Add a photo of the sample or of the slip"><ImagePlus class="size-4"/><span class="sr-only">Add a photo</span><input class="sr-only" type="file" accept="image/jpeg,image/png,image/webp" multiple disabled={!!uploading||busy} onchange={e=>addPhotos(row,e)}/></label>{/if}
{/snippet}

<!-- One sample, on its invoice's card or among those on none. rows: what the card shows, as a product's box for stock is on its last row. -->
{#snippet sample(row:Row,rows:Row[])}{const {bill,line,test}=$derived(row)}{const others=$derived(line.tests.filter(t=>t.id!==test.id))}
 <li class="grid gap-x-5 gap-y-2.5 border-t px-4 py-3.5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center sm:px-5">
  <div class="grid min-w-0 gap-1.5">
   <div class="flex flex-wrap items-baseline gap-x-2"><span class="min-w-0 truncate text-base font-medium" translate="no">{line.description}</span>{#if line.netWeightMg}<span class="label tabular-nums">{grams(line.netWeightMg)}</span>{/if}{#if bill.own&&!line.productId}{#if bill.customerName}<span class="label" translate="no">{bill.customerName}</span>{/if}{:else if line.touchBps}<span class="label tabular-nums">{percent(line.touchBps)}</span>{:else}<span class="text-xs font-medium text-amber-800">No purity yet</span>{/if}{#if bill.own&&line.productId}<span class="label">From stock</span>{/if}{#if line.stockTouchBps}<span class="label tabular-nums"><span>{keepsStock(bill,line)?'In stock at':'From stock at'}</span> {percent(line.stockTouchBps)}</span>{:else if tab==='waiting'&&pointsOf(line)}<span class="label tabular-nums"><span>Points for stock</span> {points(pointsOf(line))}</span>{/if}{#if line.rackName}<span class="label" translate="no">{line.rackName}</span>{/if}</div>
   <div class="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-sm">
    <span class="inline-flex items-center gap-1.5 font-medium"><FlaskConical class="size-3.5 text-muted-foreground"/><span translate="no">{placeName(test.placeId)}</span></span>
    <span class="label tabular-nums">{grams(test.weightMg)}</span>{#if !bill.own}<span class="label">{test.before?'Before Remove':'After Remove'}</span>{/if}
    <span class={['text-xs',!test.done&&daysOut(test)>=7?'font-medium text-amber-800':'text-muted-foreground']}>{test.done?dateLabel(test.done):ago(daysOut(test))}</span>
    {#if test.note}<span class="label italic">{test.note}</span>{/if}
   </div>
   {#if others.length}<div class="flex flex-wrap items-center gap-1.5">{#each others as t (t.id)}<span class={['inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium tabular-nums',t.done?'bg-emerald-500/15 text-emerald-700':'bg-amber-500/15 text-amber-800']}><span translate="no">{placeName(t.placeId)}</span><span>{!t.done?'Waiting':t.touchBps?percent(t.touchBps):'No purity'}</span></span>{/each}</div>{/if}
  </div>
  <div class="flex flex-wrap items-end gap-2 sm:justify-end">
   {@render photos(row)}
   {#if tab==='waiting'}
    {#if writable}<Button variant="ghost" size="icon-sm" class="mb-1.5" aria-expanded={!!extra[test.id]} aria-label="Date, note and more" title="Date, note and more" onclick={()=>open(row)}><ChevronDown class={['transition-transform',extra[test.id]&&'rotate-180']}/></Button>
     <div class="ml-auto flex items-end gap-2 sm:ml-0">
      <label class="grid w-32 gap-1"><span class="label">{bill.own?'Purity (%)':'Invoice purity (%)'}</span><Input data-touch aria-label={`Purity of ${line.description} in percent`} class="h-11 text-right text-lg font-semibold tabular-nums" type="number" inputmode="decimal" min="0.01" max="100" step="0.01" placeholder="0.00" enterkeyhint="next" bind:value={typed[test.id]} onkeydown={next}/></label>
      {#if hasStockBox(row,rows)}{const key=$derived(lineKey(bill,line))}<label class="grid w-36 gap-1"><span class="label">Stored in stock at (%)</span><Input aria-label={`Purity of ${line.description} in stock, in percent`} title={foundOf(line)?'What stock keeps the goods at; the invoice keeps its own purity':line.tests.length>1?'Opens once all its places have answered, or with Do not wait':'Type the purity first'} class="h-11 text-right text-lg tabular-nums" type="number" inputmode="decimal" min="0.01" max="100" step="0.01" placeholder="0.00" enterkeyhint="next" disabled={!foundOf(line)} bind:value={()=>stockShown(bill,line),v=>stockTyped[key]=v||null} onblur={()=>{if(stockTyped[key]===null)delete stockTyped[key]}} onkeydown={next}/></label>{/if}
     </div>{/if}
   {:else}
    <span class="ml-auto text-right sm:ml-0"><span class={['block text-xl font-semibold tabular-nums',test.touchBps?'text-emerald-700':'text-muted-foreground']}>{test.touchBps?percent(test.touchBps):'No purity'}</span>{#if test.wasBps&&test.touchBps&&(line.productId||!bill.own)}<span class="label tabular-nums">{#if test.wasBps>0}<span>Was</span> {percent(test.wasBps)}{:else}<span>Had no purity</span>{/if}</span>{/if}{#if bill.own&&line.fineMg}<span class="label block tabular-nums"><span>Fine</span> {grams(line.fineMg)}</span>{/if}</span>
    {#if writable}<Button variant="ghost" size="icon-sm" aria-label="Take this purity back" title="Take this purity back" disabled={busy} onclick={()=>askUndo(row)}><Undo2/></Button>{/if}
   {/if}
  </div>
  {#if tab==='waiting'&&extra[test.id]}<div class="come grid gap-3 rounded-md bg-muted p-3 sm:col-span-2 sm:grid-cols-[11rem_minmax(0,1fr)_auto] sm:items-end">
   <label class="field"><span class="label">Came on</span><Input type="date" min={test.given} max={today()} bind:value={extra[test.id].done}/></label>
   <label class="field"><span class="label">Note</span><Input maxlength={300} placeholder="e.g. slip number" bind:value={extra[test.id].note}/></label>
   <div class="flex flex-wrap gap-2"><Button variant="outline" disabled={busy} onclick={()=>askClose(row)}>No purity will come</Button>{#if bill.own}<Button variant="outline" disabled={busy} onclick={()=>askRemove(row)}><Trash2 data-icon="inline-start"/>Remove</Button>{/if}</div>
  </div>{/if}
 </li>
{/snippet}

<div class="grid gap-5">
 <header class="flex flex-wrap items-end justify-between gap-x-6 gap-y-3">
  <div class="rise min-w-0"><h2 class="text-3xl font-semibold tracking-tight md:text-4xl">Purity Counter</h2><p class="mt-1 max-w-xl text-base text-muted-foreground">Type a purity when it comes. The invoice, the stock and the rack take it by themselves.</p></div>
  <div class="flex flex-wrap gap-2"><Button variant="outline" onclick={()=>{changing='';placesOpen=true}}><MapPin data-icon="inline-start"/>Purity places</Button>{#if writable}<Button onclick={()=>addOpen=true}><Plus data-icon="inline-start"/>Add sample</Button>{/if}</div>
 </header>

 <dl class="grid grid-cols-3 gap-2 sm:gap-3">
  {#each [['Samples out',lists.waiting?String(out.length):'–'],['Weight out',lists.waiting?grams(outMg):'–'],['Longest out',lists.waiting?(out.length?ago(longest):'–'):'–']] as [name,value],n (name)}
   <div class="rise surface min-w-0 p-3.5 sm:p-5" style:--n={n+1}><dt class="label sm:text-sm">{name}</dt><dd class="mt-0.5 truncate text-xl font-semibold tracking-tight tabular-nums sm:text-3xl">{value}</dd></div>
  {/each}
 </dl>

 {#if told}<section class="come surface grid gap-2 p-4" role="status" aria-label="What was saved">
  <div class="flex items-start justify-between gap-3"><h3 class="font-semibold">What happened</h3><Button variant="ghost" size="icon-sm" aria-label="Close" onclick={()=>told=null}><X/></Button></div>
  {#if told.confirmed.length}<p class="flex items-start gap-2 text-sm"><CircleCheck class="mt-0.5 size-4 shrink-0 text-emerald-600"/><span><span>Confirmed after purity</span>: <span translate="no">{told.confirmed.join(', ')}</span></span></p>{/if}
  {#each told.words as w}<p class="flex items-start gap-2 text-sm"><ArrowRight class="mt-0.5 size-4 shrink-0 text-muted-foreground"/>{w}</p>{/each}
  {#each told.failed as f}<p class="flex items-start gap-2 text-sm text-destructive"><TriangleAlert class="mt-0.5 size-4 shrink-0"/><span><span class="font-medium" translate="no">{f.code}</span>: {f.error}</span></p>{/each}
 </section>{/if}

 <div class="flex flex-wrap items-center gap-3">
  <Tabs.Root bind:value={tab}><Tabs.List><Tabs.Trigger value="waiting">Waiting</Tabs.Trigger><Tabs.Trigger value="done">Came back</Tabs.Trigger></Tabs.List></Tabs.Root>
  <div class="relative min-w-48 flex-1 sm:max-w-sm"><Search class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"/><Input class="pl-9" type="search" aria-label="Search samples" placeholder="Product, party, invoice or place" bind:value={q}/></div>
  {#if only}<Button variant="secondary" size="sm" onclick={()=>go('/purity',true)}><span translate="no">{codeOf(only)}</span> only<X data-icon="inline-end"/></Button>{/if}
 </div>
 {#if placesOut.length>1||place}<div class="no-scrollbar -mx-3 flex gap-1.5 overflow-x-auto px-3 sm:mx-0 sm:flex-wrap sm:px-0" role="radiogroup" aria-label="Purity place">
  {#each [{id:'',name:'All places'},...placesOut] as p (p.id)}<button type="button" role="radio" aria-checked={place===p.id} class={['press inline-flex shrink-0 items-center gap-1.5 rounded-md px-3 py-1.5 text-sm font-medium pointer-coarse:py-2',place===p.id?'bg-foreground text-background':'bg-secondary text-secondary-foreground hover:bg-accent']} onclick={()=>place=p.id}><span translate={p.id?'no':undefined}>{p.name}</span>{#if tab==='waiting'}<span class="tabular-nums opacity-60">{p.id?inPlace(p.id):out.length}</span>{/if}</button>{/each}
 </div>{/if}

 {#if failed&&!list}<div class="surface grid justify-items-center gap-3 p-8 text-center"><p>{failed}</p><Button variant="outline" onclick={()=>load(tab)}>Try again</Button></div>
 {:else if !list}<div class="grid gap-3" aria-busy="true">{#each [1,2,3] as n (n)}<Skeleton class="h-32 rounded-lg"/>{/each}</div>
 {:else}
  {#if own.length}<section class="rise surface overflow-hidden" aria-label="Without an invoice">
   <header class="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 pt-3.5 pb-2.5 sm:px-5"><h3 class="font-semibold">Without an invoice</h3><span class="label tabular-nums">{many(own.length,'sample')}</span></header>
   <ul>{#each own as row (row.test.id)}{@render sample(row,own)}{/each}</ul>
  </section>{/if}
  {#each bills as {bill,rows},n (bill.id)}
   <section class="rise surface overflow-hidden" style:--n={Math.min(n,8)} aria-label={bill.code}>
    <header class="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 pt-3.5 pb-2.5 sm:px-5">
     <a class="font-semibold hover:underline" href={`/invoices/${bill.id}`} translate="no">{bill.code}</a><span class="min-w-0 truncate" translate="no">{bill.customerName}</span><span class="label">{invoiceTypes[bill.type]??'Sales'} · {dateLabel(bill.date)}</span>
     <span class={['ml-auto rounded-full px-2.5 py-0.5 text-xs font-medium',bill.afterTouch?'bg-blue-500/12 text-blue-700':bill.status==='draft'?'bg-secondary text-secondary-foreground':'bg-emerald-500/15 text-emerald-700']}>{bill.afterTouch?'Confirms after purity':bill.status==='draft'?'Pending':'Confirmed'}</span>
    </header>
    <ul>{#each rows as row (row.test.id)}{@render sample(row,rows)}{/each}</ul>
   </section>
  {/each}
  {#if !own.length&&!bills.length}<Empty.Root class="surface rise py-14"><Empty.Header><Empty.Media variant="icon"><FlaskConical/></Empty.Media><Empty.Title class="text-xl">{q||place||only?'No sample matches':tab==='waiting'?'Nothing is out for purity':'No purity has come yet'}</Empty.Title><Empty.Description>{q||place||only?'Clear the search or choose all places.':'On an invoice, tick its products and press Give for purity, or add a sample that is on no invoice. They wait here until the purity comes.'}</Empty.Description></Empty.Header>
    <Empty.Content>{#if q||place||only}<Button variant="outline" onclick={()=>{q='';place='';if(only)go('/purity',true)}}>Show all</Button>{:else if writable&&tab==='waiting'}<div class="flex flex-wrap justify-center gap-2"><Button onclick={()=>addOpen=true}><Plus data-icon="inline-start"/>Add sample</Button><Button variant="outline" href="/invoices/new">New invoice</Button></div>{/if}</Empty.Content></Empty.Root>{/if}
  {#if tab==='done'&&(list.next||list.nextOwn)}<Button variant="outline" class="justify-self-center" disabled={loadingMore} onclick={showMore}>{loadingMore?'Loading…':'Show more'}</Button>{/if}
 {/if}

 {#if entered.length}<div class="bar-up sticky bottom-[calc(var(--tabbar-h)+0.75rem)] z-20 flex flex-wrap items-center gap-x-4 gap-y-2.5 rounded-xl border bg-background/85 p-3 pl-4 shadow-xl backdrop-blur-xl lg:bottom-4" role="group" aria-label="Save the purities">
  <span class="font-semibold tabular-nums">{entered.length} {entered.length===1?'purity':'purities'}</span>
  {#if several}<label class="flex items-center gap-2 text-sm"><span class="text-muted-foreground">Several places</span><NativeSelect size="sm" aria-label="Which purity a product given to several places takes" bind:value={pick}>{#each touchPicks as [v,name] (v)}<option value={v}>{name}</option>{/each}</NativeSelect></label>{/if}
  {#if half}<label class="flex items-center gap-2 text-sm"><Checkbox bind:checked={now}/>Do not wait for the other places</label>{/if}
  <Button id="touch-save" class="ml-auto" disabled={busy} onclick={saveAll}><Check data-icon="inline-start"/>{busy?'Saving…':'Save purity'}</Button>
 </div>{/if}
</div>

<Dialog.Root open={!!ask} onOpenChange={v=>{if(!v)ask=null}}><Dialog.Content class="sm:max-w-sm">{#if ask}<Dialog.Header><Dialog.Title>{ask.title}</Dialog.Title><Dialog.Description>{ask.text}</Dialog.Description></Dialog.Header>
 <Dialog.Footer><Button variant="ghost" onclick={()=>ask=null}>Cancel</Button><Button disabled={busy} onclick={doAsked}>{ask.yes}</Button></Dialog.Footer>{/if}</Dialog.Content></Dialog.Root>

{#if writable}<TouchAdd bind:open={addOpen} {store} added={()=>{tab='waiting';void loadAll()}}/>{/if}

<Dialog.Root bind:open={placesOpen}><Dialog.Content class="sm:max-w-lg"><Dialog.Header><Dialog.Title>Purity places</Dialog.Title><Dialog.Description>Where you give samples to find their purity.</Dialog.Description></Dialog.Header>
 {#if writable}{#if changing==='new'}<TouchPlaceForm done={()=>changing=''}/>{:else}<Button variant="outline" class="justify-self-start" onclick={()=>changing='new'}><Plus data-icon="inline-start"/>Add place</Button>{/if}{/if}
 <ul class="grid max-h-[50vh] gap-px overflow-y-auto rounded-lg border bg-border">{#each touchPlaces.open as p (p.id)}<li class="bg-card">
  {#if changing===p.id}<div class="p-1.5"><TouchPlaceForm place={p} done={()=>changing=''}/></div>
  {:else}<div class="flex min-h-12 items-center gap-2 py-2 pr-1.5 pl-3.5">
   <div class="min-w-0 flex-1"><div class="truncate font-medium" translate="no">{p.name}</div>{#if p.phone||p.location}<div class="label flex flex-wrap gap-x-3" translate="no">{#if p.phone}<a class="inline-flex items-center gap-1 hover:underline" href={callPlace(p.phone)}><Phone class="size-3"/>{p.phone}</a>{/if}{#if p.location}<span class="inline-flex min-w-0 items-center gap-1"><MapPin class="size-3 shrink-0"/>{p.location}</span>{/if}</div>{/if}</div>
   {#if inPlace(p.id)}<span class="label tabular-nums">{many(inPlace(p.id),'sample')}</span>{/if}
   {#if writable}<Button variant="ghost" size="icon-sm" aria-label={`Edit ${p.name}`} title="Edit" onclick={()=>changing=p.id}><Pencil/></Button><Button variant="ghost" size="icon-sm" aria-label={`Delete ${p.name}`} title="Delete" disabled={placeBusy} onclick={()=>dropPlace(p)}><Trash2/></Button>{/if}
  </div>{/if}
 </li>{:else}<li class="label bg-card px-3.5 py-6 text-center">No places yet.</li>{/each}</ul>
</Dialog.Content></Dialog.Root>
