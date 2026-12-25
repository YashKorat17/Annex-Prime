<script lang="ts" module>
 type Cell=string|number|null|undefined|{t:string;h?:string;tone?:string;out?:boolean};
 type Figure={value:Cell;kind:string};
 type Fact=Figure&{label:string;note:string;more:Figure[]};
 type Card={id:string;name:string;about:string;ready:boolean;note:string;count:number;shared:boolean;fact?:Fact|null;needs:string[]};
 type Step=Card&{layer:string};
 type Layer={id:string;methods:Card[];locked:boolean;database:string};
 type Col={key:string;label:string;kind:string;view:string};
 type Line={name:string;values:(number|null)[];dashed:boolean;bars:boolean};
 type Drawing={title:string;xs:string[];x:string;kind:string;zero:boolean;series:Line[];band?:{lo:(number|null)[];hi:(number|null)[]}|null};
 type Sheet={id:string;layer:string;name:string;about:string;ready:boolean;note:string;at:string;count:number;needs:{id:string;name:string}[];usedBy:{id:string;name:string}[];views:{id:string;name:string}[];cols:Col[];rows:{key:string;cells:Record<string,Cell>}[];facts:Fact[];chart?:Drawing|null};
</script>

<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Database, ExternalLink, Link2, Lock, RefreshCw, Search, Telescope, Workflow } from '@lucide/svelte';
 import * as Table from '$lib/components/ui/table';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import SeriesChart from './SeriesChart.svelte';
 import { api } from '$lib/api';
 import { fit } from '$lib/fit';
 import { go, route } from '$lib/router.svelte';
 import { dateLabel, grams, money, percent } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The statistics' three layers (backend general/layers): what is gathered, how it hangs together, and what comes next with
 // how wrong it was. The server says which methods there are, their columns, figures and charts, so a method added there
 // shows here by itself; this page only knows how to write each kind of value. ?layer= is the layer, ?m= the method open.
 // With neither, the page shows the process: each piece of data from where it is collected, through what it is related
 // to, to what is predicted from it.
 let {store}:{store:WorkspaceStore}=$props();
 const LAYERS=[['data','Data','What is gathered: your customers, products and stock, and the market’s prices, holidays and news.',Database],['relations','Relations','How it hangs together: what goes with what, made from the data.',Link2],['predictions','Predictions','What comes next, how far off it was before, and the correction it gets.',Telescope]] as const;

 let layers=$state<Layer[]>([]);let at=$state('');let failed=$state('');let loading=$state(false);
 let sheet=$state.raw<Sheet|null>(null);let sheetFailed=$state('');
 let method=$derived(route.query.get('m')??'');
 let chosen=$derived(route.query.get('layer')??'');
 let layerId=$derived((method&&layers.find(l=>l.methods.some(m=>m.id===method))?.id)||(LAYERS.some(l=>l[0]===chosen)?chosen:'process'));
 let layer=$derived(layers.find(l=>l.id===layerId));
 const layerLink=(id:string)=>`/ai?tab=layers${id==='process'?'':`&layer=${id}`}`;
 const link=(id:string)=>`/ai?tab=layers&m=${encodeURIComponent(id)}`;
 // A news headline's address comes from the feed: only a page of the app or a web address becomes a link, never a script.
 const safeLink=(h?:string)=>h&&/^(\/(?![\/\\])|https?:\/\/)/i.test(h)?h:'';

 async function load(){loading=true;try{const d=(await api<{data:{at:string;layers:Layer[]}}>(`/ai/layers?metal=${encodeURIComponent(store.metal)}`)).data;layers=d.layers;at=d.at;failed=''}catch(e){failed=(e as Error).message}finally{loading=false}}
 // The sheet asked for last is the one shown: a slow answer of an earlier one is let go.
 let asked=0;let shownFor='';
 async function open(id:string){const n=++asked;const what=`${store.metal}/${id}`;if(shownFor!==what){shownFor=what;sheet=null;search='';limit=50;sort=null}sheetFailed='';
  try{const d=(await api<{data:Sheet}>(`/ai/layers/${encodeURIComponent(id)}?metal=${encodeURIComponent(store.metal)}`)).data;if(n!==asked)return;sheet=d;if(!d.views.some(v=>v.id===view))view=d.views[0]?.id??''}catch(e){if(n===asked)sheetFailed=(e as Error).message}}
 $effect(()=>{store.metal;untrack(()=>void load())});
 $effect(()=>{store.metal;const id=method;if(id)untrack(()=>void open(id));else{asked++;shownFor='';sheet=null}});
 // Live: after a bill or a record is saved anywhere, a moment later (once for a burst). The server works them out again at
 // most once a minute.
 let seen=untrack(()=>JSON.stringify(store.changes));let timer:ReturnType<typeof setTimeout>|undefined;
 const again=()=>{void load();if(method)void open(method)};
 $effect(()=>{const now=JSON.stringify(store.changes);if(now===seen)return;seen=now;clearTimeout(timer);timer=setTimeout(again,3000)});

 // ---------- how each kind of value is written ----------
 const plain=(v:number,dp=0)=>v.toLocaleString('en-IN',{maximumFractionDigits:dp});
 const signed=(v:number,dp:number)=>`${v>0?'+':v<0?'−':''}${Math.abs(v).toFixed(dp)}%`;
 const monthName=(m:string)=>new Date(`${m}-01T12:00:00`).toLocaleDateString('en-GB',{month:'short',year:'numeric'});
 const clock=(minutes:number)=>`${String(Math.floor(minutes/60)).padStart(2,'0')}:${String(Math.floor(minutes%60)).padStart(2,'0')}`;
 const when=(ms:number)=>{const d=new Date(ms);return `${d.getDate()} ${d.toLocaleDateString('en-GB',{month:'short'})}, ${clock(d.getHours()*60+d.getMinutes())}`};
 function write(kind:string,v:Cell):string{
  if(v===null||v===undefined)return '—';
  if(typeof v==='object')return v.t;
  if(typeof v==='string')return kind==='date'?dateLabel(v):kind==='month'?monthName(v):v;
  switch(kind){
   case 'weight':case 'fine':return grams(Math.round(v));
   case 'money':return money(Math.round(v));
   case 'percent':return percent(Math.round(v));
   case 'chance':return `${Math.round(v/100)}%`;
   case 'move':return signed(v/100,1);
   case 'score':return signed(v,2);
   case 'ratio':return `${plain(v,2)}×`;
   case 'decimal':return plain(v,1);
   case 'days':return `${plain(v)} ${Math.abs(v)===1?'day':'days'}`;
   case 'time':return clock(v);
   case 'when':return when(v);
   case 'price':return plain(v,2);
   default:return plain(v);
  }
 }
 // Fine is named beside its weight in a tile; a column says it in its heading.
 const big=(f:Figure)=>f.kind==='fine'&&typeof f.value==='number'?`${write('fine',f.value)} fine`:write(f.kind,f.value);
 // {0} and {1} in a note stand for the figures that come with it.
 const noteOf=(f:Fact)=>f.note.replace(/\{(\d)\}/g,(all,i)=>f.more[+i]?big(f.more[+i]):all);
 const words=new Set(['text','note','name','status','customer','product','link','date','month','when']);
 const rightWay=(kind:string)=>words.has(kind)?'':'num';
 const tone=(kind:string,v:Cell)=>(kind==='move'||kind==='score')&&typeof v==='number'&&v!==0?(v>0?'text-emerald-700':'text-red-700'):'';
 const badge:Record<string,string>={good:'border-emerald-300 bg-emerald-50 text-emerald-800',warn:'border-amber-300 bg-amber-50 text-amber-800',bad:'border-red-300 bg-red-50 text-red-800'};
 // How wide a column is at the least, so that a name or a sentence is not broken into a word a line.
 const wide:Record<string,string>={text:'min-w-28',name:'min-w-28',customer:'min-w-40',product:'min-w-40',note:'min-w-56',link:'min-w-72',date:'whitespace-nowrap',month:'whitespace-nowrap',when:'whitespace-nowrap'};
 // Names people gave (customers, products, categories) are never put into another language.
 const asIs=(kind:string)=>['customer','product','name','link'].includes(kind)?'no':undefined;

 // ---------- the open sheet's table ----------
 let view=$state('');let search=$state('');let limit=$state(50);
 let sort=$state<{key:string;up:boolean}|null>(null);
 let cols=$derived((sheet?.cols??[]).filter(c=>!c.view||c.view===view));
 // A row that says nothing in the chosen view (a word has no "how often right") is left out of it.
 let inView=$derived((sheet?.rows??[]).filter(r=>!view||!cols.some(c=>c.view)||cols.some(c=>c.view&&r.cells[c.key]!==undefined&&r.cells[c.key]!==null)));
 let found=$derived.by(()=>{const q=search.trim().toLowerCase();if(!q)return inView;const named=cols.filter(c=>words.has(c.kind));return inView.filter(r=>named.some(c=>write(c.kind,r.cells[c.key]).toLowerCase().includes(q)))});
 const order=(v:Cell)=>v===null||v===undefined?null:typeof v==='object'?v.t.toLowerCase():typeof v==='string'?v.toLowerCase():v;
 let rows=$derived.by(()=>{const s=sort;if(!s)return found;const way=s.up?1:-1;
  // What has no value stays at the end, whichever way it is sorted.
  return found.slice().sort((a,b)=>{const x=order(a.cells[s.key]),y=order(b.cells[s.key]);if(x===null||y===null)return x===y?0:x===null?1:-1;return (x<y?-1:x>y?1:0)*way})});
 // First the highest (a name: A first), then the other way, then as it came.
 function sortBy(c:Col){const first=words.has(c.kind)&&c.kind!=='date'&&c.kind!=='when'&&c.kind!=='month';sort=sort?.key!==c.key?{key:c.key,up:first}:sort.up===first?{key:c.key,up:!first}:null}

 let chart=$derived(sheet?.chart);
 // On a day's chart the dashed line is the time the market was shut: grey, for no price moved then.
 let lines=$derived((chart?.series??[]).map((s,i)=>({...s,slot:chart?.x==='time'&&s.dashed?0 as const:([1,2,3] as const)[i%3]})));
 // The axis writes rupees short (₹1.2 L); the tooltip has them whole.
 const lakhs=new Intl.NumberFormat('en-IN',{style:'currency',currency:'INR',notation:'compact',maximumFractionDigits:1});
 const tick=(v:number)=>chart?.kind==='money'?lakhs.format(v/100):write(chart?.kind??'',v);
 const xLabel=(x:string)=>chart?.x==='date'?dateLabel(x).replace(/ \d{4}$/,''):chart?.x==='month'?monthName(x):chart?.x==='time'?clock(Number(x)):x;
 let ready=$derived((l?:Layer)=>l?.methods.filter(m=>m.ready).length??0);

 // ---------- the process: collected, then related, then predicted ----------
 let every=$derived<Step[]>(layers.flatMap(l=>l.methods.map(m=>({...m,layer:l.id}))));
 let locked=$derived(layers.some(l=>l.id==='predictions'&&l.locked));
 let checked=$derived(every.find(m=>m.id==='errors'));
 // The methods made from this one, those made from them, and so on; the other way round, what this one is made from.
 function onward(id:string){const got=new Set([id]);for(let more=true;more;){more=false;for(const m of every)if(!got.has(m.id)&&m.needs.some(n=>got.has(n))){got.add(m.id);more=true}}return got}
 function backward(id:string){const got=new Set([id]);for(let more=true;more;){more=false;for(const m of every)if(got.has(m.id))for(const n of m.needs)if(!got.has(n)){got.add(n);more=true}}return got}
 // The check of the predictions is made from all of them, so it is told of once above and is no step of any one piece.
 const steps=(ids:Set<string>)=>LAYERS.map(([id])=>every.filter(m=>m.layer===id&&ids.has(m.id)&&(m.id!=='errors'||m.id===method)));
 // What goes all the way to a prediction comes first, then what is only related, then what is only collected.
 let flows=$derived(every.filter(m=>m.layer==='data').map(m=>{const [,related,predicted]=steps(onward(m.id));return {m,related,predicted,far:predicted.length?0:related.length?1:2}}).sort((a,b)=>a.far-b.far));
 let chain=$derived(method&&every.some(m=>m.id===method)?steps(new Set([...backward(method),...onward(method)])):null);
</script>

{#snippet value(kind:string,v:Cell)}
 {#if v===null||v===undefined}<span class="text-muted-foreground">—</span>
 {:else if kind==='status'&&typeof v==='object'}<span class={['inline-flex items-center rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap',badge[v.tone??'']??'bg-muted']}>{v.t}</span>
 {:else if typeof v==='object'}{const to=$derived(safeLink(v.h))}{#if to&&v.out}<a class="hover:underline" href={to} target="_blank" rel="noopener noreferrer" translate="no">{v.t}<ExternalLink class="ml-1 inline size-3 text-muted-foreground"/></a>{:else if to}<a class="font-medium hover:underline" href={to} translate="no">{v.t}</a>{:else}<span class="font-medium" translate="no">{v.t}</span>{/if}
 {:else if kind==='chance'&&typeof v==='number'}<span class="inline-flex items-center gap-2"><span class="h-1.5 w-12 overflow-hidden rounded-full bg-muted" aria-hidden="true"><span class="block h-full rounded-full bg-primary" style:width={`${v/100}%`}></span></span>{write(kind,v)}</span>
 {:else}<span class={tone(kind,v)} translate={asIs(kind)}>{write(kind,v)}</span>{/if}
{/snippet}

{#snippet nothing(title:string,text:string,retry?:()=>void)}<div class="grid justify-items-center gap-2 rounded-lg border px-4 py-10 text-center"><p class="font-medium">{title}</p><p class="label max-w-prose">{text}</p>{#if retry}<Button class="mt-1" onclick={retry}>Try again</Button>{/if}</div>{/snippet}

<!-- One step of the process with the methods in it, each with its first figure. The open method is marked. -->
{#snippet step(n:number,title:string,list:Step[],none:string)}<div class="grid min-w-0 flex-1 content-start gap-1 rounded-md border p-3">
 <span class="label text-xs"><span class="tabular-nums">{`${n} · `}</span><span>{title}</span></span>
 {#each list as m (m.id)}<a href={link(m.id)} aria-current={m.id===method?'true':undefined} class={['-mx-1.5 grid min-w-0 rounded-md px-1.5 py-1 hover:bg-muted',m.id===method&&'bg-muted']}>
  <span class="text-sm font-medium">{m.name}</span>
  <span class="label text-xs">{#if m.fact}<span class="tabular-nums text-foreground" translate={asIs(m.fact.kind)}>{big(m.fact)}</span>{' '}<span>{m.fact.label}</span>{:else}Not enough yet{/if}</span>
 </a>{:else}<p class="label text-sm">{none}</p>{/each}
</div>{/snippet}

{#snippet way(data:Step[],related:Step[],predicted:Step[])}<div class="flex flex-col gap-1.5 md:flex-row md:items-stretch">
 {@render step(1,'Collected',data,'Nothing collected')}
 {@render arrow()}{@render step(2,'Related',related,'Nothing is related to it yet')}
 {@render arrow()}{@render step(3,'Predicted',predicted,locked?'Predictions are off for you':'Nothing is predicted from it yet')}
</div>{/snippet}

{#snippet arrow()}<span class="self-center text-muted-foreground" aria-hidden="true"><ArrowDown class="size-4 md:hidden"/><ArrowRight class="hidden size-4 md:block"/></span>{/snippet}

<div class="grid gap-4">
 <!-- The process, then the three layers it goes through, the lower first: the way the figures are made. -->
 <div class="grid grid-cols-2 gap-2 sm:gap-3 lg:grid-cols-4">
  <a href={layerLink('process')} aria-current={layerId==='process'?'true':undefined} class={['grid min-w-0 content-start gap-1 rounded-lg border p-2.5 hover:bg-muted sm:p-4',layerId==='process'&&'border-foreground bg-muted/40']}>
   <span class="flex items-center gap-2 text-xs font-semibold sm:text-base"><Workflow class="hidden size-4 shrink-0 sm:block"/><span class="truncate">Process</span></span>
   <span class="label text-xs">How each piece of data is collected, then related, then predicted from.</span>
  </a>
  {#each LAYERS as [id,name,about,Icon],i (id)}{const l=$derived(layers.find(x=>x.id===id))}
   <a href={layerLink(id)} aria-current={layerId===id?'true':undefined} class={['grid min-w-0 content-start gap-1 rounded-lg border p-2.5 hover:bg-muted sm:p-4',layerId===id&&'border-foreground bg-muted/40']}>
    <span class="flex items-center gap-2 text-xs font-semibold sm:text-base"><Icon class="hidden size-4 shrink-0 sm:block"/><span class="truncate"><span class="tabular-nums">{`${i+1} · `}</span><span>{name}</span></span></span>
    <span class="label hidden text-xs sm:block">{about}</span>
    {#if l}<span class="label text-xs">{#if l.locked}<Lock class="mr-1 inline size-3"/>Locked{:else}{ready(l)} of {l.methods.length} ready{/if}</span>{/if}
    {#if l?.database}<code class="label hidden truncate text-[11px] sm:block" translate="no">{l.database}</code>{/if}
   </a>
  {/each}
 </div>

 {#if !method}
  {#if failed&&!layers.length}{@render nothing('The figures could not be worked out',failed,()=>void load())}
  {:else if !layers.length}<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3" aria-label="Working out your figures…">{#each {length:6} as _,i (i)}<Skeleton class="h-28 rounded-lg"/>{/each}</div>
  {:else if layerId==='process'}
   <div class="flex items-start justify-between gap-2"><p class="label max-w-prose text-sm"><span>First the data is collected, then it is related to other data, and only then something is predicted from it.</span>{#if checked}{' '}<span>When the predicted day comes, the prediction is checked against what happened, and how far off it was corrects the next one.</span>{' '}<a class="font-medium text-foreground underline underline-offset-4" href={link('errors')}>{checked.name}</a>{/if}</p><Button variant="outline" size="icon" onclick={again} disabled={loading} aria-label="Load again"><RefreshCw class={loading?'animate-spin':''}/></Button></div>
   <ol class="grid gap-4">{#each flows as f (f.m.id)}<li class="grid min-w-0 gap-2 rounded-lg border p-3 sm:p-4"><div class="grid gap-0.5"><span class="font-medium">{f.m.name}</span><span class="label text-xs">{f.m.about}</span></div>{@render way([f.m],f.related,f.predicted)}</li>{/each}</ol>
  {:else if layer?.locked}{@render nothing('Predictions','Predictions are off for you. Ask AnnexOne to turn them on.')}
  {:else if layer}
   <div class="flex items-center justify-between gap-2"><p class="label text-sm">Open one for its table and chart. Worked out at {new Date(at).toLocaleTimeString('en-IN',{hour:'2-digit',minute:'2-digit'})}.</p><Button variant="outline" size="icon" onclick={again} disabled={loading} aria-label="Load again"><RefreshCw class={loading?'animate-spin':''}/></Button></div>
   <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
    {#each layer.methods as m (m.id)}
     <a href={link(m.id)} class="grid min-w-0 content-start gap-2 rounded-lg border p-4 hover:bg-muted">
      <span class="font-medium">{m.name}</span>
      {#if m.fact}<span class="min-w-0"><span class="block text-xl font-semibold tabular-nums" {@attach fit} translate={asIs(m.fact.kind)}>{big(m.fact)}</span><span class="label block text-xs">{m.fact.label}{#if m.fact.note}{' · '}<span>{noteOf(m.fact)}</span>{/if}</span></span>
      {:else}<span class="label text-sm">Not enough yet. {m.note}</span>{/if}
      <span class="label text-xs">{m.about}</span>
     </a>
    {/each}
   </div>
  {/if}
 {:else}
  <div class="flex flex-wrap items-start gap-3">
   <Button variant="outline" size="icon" href={layerLink(layerId)} aria-label="All of this layer"><ArrowLeft/></Button>
   <div class="grid min-w-0 flex-1 gap-0.5"><h3 class="font-semibold">{sheet?.name??layer?.methods.find(m=>m.id===method)?.name??''}</h3><p class="label text-sm">{sheet?.about??layer?.methods.find(m=>m.id===method)?.about??''}</p></div>
   <Button variant="outline" size="icon" onclick={()=>void open(method)} aria-label="Load again"><RefreshCw/></Button>
  </div>
  {#if sheetFailed&&!sheet}{@render nothing('This could not be shown',sheetFailed,()=>void open(method))}
  {:else if !sheet}<div class="grid gap-3" aria-label="Loading…"><div class="grid grid-cols-2 gap-3 lg:grid-cols-4">{#each {length:4} as _,i (i)}<Skeleton class="h-24 rounded-lg"/>{/each}</div><Skeleton class="h-64 rounded-lg"/></div>
  {:else}
   <!-- Where this one stands in the process: what it is made from, and what is made from it. -->
   {#if chain}{@render way(chain[0],chain[1],chain[2])}{/if}
   {#if sheet.facts.length}<div class="grid grid-cols-2 gap-3 lg:grid-cols-4">{#each sheet.facts as f (f.label)}<div class="min-w-0 rounded-lg border p-4"><div class="label text-sm">{f.label}</div><div class={['mt-1 text-xl font-semibold tabular-nums sm:text-2xl',tone(f.kind,f.value)]} {@attach fit} translate={asIs(f.kind)}>{#if typeof f.value==='object'&&f.value?.h}<a class="hover:underline" href={f.value.h}>{f.value.t}</a>{:else}{big(f)}{/if}</div>{#if f.note}<p class="label mt-1 text-xs">{noteOf(f)}</p>{/if}</div>{/each}</div>{/if}
   {#if chart}<div class="grid gap-3 rounded-lg border p-4"><h4 class="font-semibold">{chart.title}</h4><SeriesChart label={chart.title} xs={chart.xs} series={lines} band={chart.band?{low:chart.band.lo,high:chart.band.hi}:undefined} format={v=>write(chart?.kind??'',v)} {tick} dateOf={xLabel} zero={chart.zero} height={240}/></div>{/if}
   {#if sheet.rows.length}
    <div class="flex flex-wrap items-center gap-2">
     {#if sheet.views.length}<ToggleGroup.Root type="single" value={view} onValueChange={v=>{if(v){view=v;sort=null}}} variant="outline" aria-label="What the figures are in">{#each sheet.views as v (v.id)}<ToggleGroup.Item value={v.id}>{v.name}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{/if}
     {#if inView.length>8}<div class="relative min-w-40 flex-1 sm:max-w-64"><Search class="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"/><Input class="pl-8" placeholder="Search" aria-label="Search" bind:value={search}/></div>{/if}
     <span class="label ml-auto text-xs">{found.length} {found.length===1?'row':'rows'}{#if sheet.count>sheet.rows.length} · the first {sheet.rows.length} of {sheet.count}{/if}</span>
    </div>
    <div class="hidden overflow-x-auto rounded-md border px-2 md:block"><Table.Root class="data-table w-full"><thead><tr>
     {#each cols as c (c.key)}<th class={rightWay(c.kind)} aria-sort={sort?.key===c.key?(sort.up?'ascending':'descending'):undefined}><button type="button" class="inline-flex items-center gap-1 hover:text-foreground" onclick={()=>sortBy(c)}>{c.label}{#if sort?.key===c.key}{#if sort.up}<ArrowUp class="size-3"/>{:else}<ArrowDown class="size-3"/>{/if}{/if}</button></th>{/each}
    </tr></thead><tbody>
     {#each rows.slice(0,limit) as r (r.key)}<tr>{#each cols as c (c.key)}<td class={[rightWay(c.kind),wide[c.kind]]}>{@render value(c.kind,r.cells[c.key])}</td>{/each}</tr>
     {:else}<tr><td colspan={cols.length} class="label">Nothing matches your search.</td></tr>{/each}
    </tbody></Table.Root></div>
    <!-- On a phone a row is a card: its name, then each figure under its heading. -->
    <ul class="grid gap-2 md:hidden">{#each rows.slice(0,limit) as r (r.key)}<li class="min-w-0 rounded-lg border p-3">
      <div class="min-w-0 [overflow-wrap:anywhere]">{@render value(cols[0].kind,r.cells[cols[0].key])}</div>
      <dl class="mt-2 grid grid-cols-2 gap-x-4 gap-y-1.5 text-sm">{#each cols.slice(1) as c (c.key)}{#if r.cells[c.key]!==undefined&&r.cells[c.key]!==null}<div class={['min-w-0',(c.kind==='link'||c.kind==='note')&&'col-span-2']}><dt class="label text-xs">{c.label}</dt><dd class="tabular-nums [overflow-wrap:anywhere]">{@render value(c.kind,r.cells[c.key])}</dd></div>{/if}{/each}</dl>
    </li>{:else}<li class="label rounded-lg border p-3">Nothing matches your search.</li>{/each}</ul>
    {#if rows.length>limit}<Button variant="outline" class="justify-self-center" onclick={()=>limit+=100}>Show more</Button>{/if}
   {:else}{@render nothing('Not enough yet',sheet.note)}{/if}
  {/if}
 {/if}
</div>
