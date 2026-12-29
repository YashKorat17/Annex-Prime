<script lang="ts">
 import { tick } from 'svelte';
 import { CornerDownLeft, Plus, ScanLine, Search, Workflow } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { go } from '$lib/router.svelte';
 import { menu, apps, settingsTabsFor, searchPages, type MenuItem } from '$lib/menu';
 import { canWrite, dateLabel, faintScores, kindLabels, kindPath, kinds, metalKinds, money, nearness, processHref, searchRank, searchScore, selfCustomer, selfLabel, type ERPRecord, type User } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { readLabelCode } from '$lib/scan';
 // Search everything: pages, settings tabs, "New …" shortcuts, and every record of both metals. Records the app holds match at
 // once; the API's spelling-tolerant vector search adds what that misses. Arrow keys move, Enter opens, a scanned QR opens its record.
 let {store,user,open=$bindable(false)}:{store:WorkspaceStore;user:User;open?:boolean}=$props();
 // score: how near the hit is to what was typed, 0 to 1 (types.ts, nearness): 60% or nearer shows in full, the rest dimmed.
 type Hit={key:string;group:string;title:string;sub:string;href:string;icon:MenuItem['icon'];metal?:string;score?:number;code?:string};
 let q=$state('');let found=$state<ERPRecord[]>([]);let scanning=$state(false);let active=$state(0);
 // The sidebar's pages and those on More apps.
 let sections=$derived([...menu(user),...apps(user)]);
 let icons=$derived(Object.fromEntries((sections??[]).flatMap(s=>s?.items??[]).map(i=>[i.href,i.icon])) as Record<string,MenuItem['icon']>);
 // Every page, settings tab and new record this person can open; a kind they cannot see has no menu icon, so it drops out. A page both the
 // sidebar and More apps list (Statistics) comes once: the results are a keyed list, and a key twice stops it from opening at all.
 let pages=$derived<Hit[]>([
  ...(sections??[]).flatMap(s=>(s?.items??[]).map(i=>({key:i.href,group:s.title||'Go to',title:i.label,sub:s.title,href:i.href,icon:i.icon}))),
  ...searchPages.map(i=>({key:i.href,group:i.section,title:i.label,sub:i.section,href:i.href,icon:i.icon})),
  ...settingsTabsFor(user).map(([v,label,icon])=>({key:`tab-${v}`,group:'Settings',title:label,sub:'Settings',href:`/settings?tab=${v}`,icon})),
  ...kinds.filter(k=>canWrite(user.role,k)&&icons[`/${kindPath(k)}`]).map(k=>({key:`new-${k}`,group:'New',title:`New ${kindLabels[k].one.toLowerCase()}`,sub:kindLabels[k].many,href:`/${kindPath(k)}/new`,icon:Plus})),
 ].filter((h,i,all)=>all.findIndex(x=>x.key===h.key)===i));
 const documents=['invoices','retail','estimates','orders','payments','expenses','commodities','works','wages'];
 // Labels printed before QR codes were editable hold "annexprime:v1:<company>:<record id>".
 const oldLabel=(text:string)=>/^annexprime:v1:[^:]+:(.+)$/.exec(text)?.[1];
 // Nearest first: an exact code, QR or old label, then by nearness (every word held is 100%; a misspelt name comes near), names
 // starting with what was typed before others as near. Records under 40% near do not show; those under 60% show dimmed.
 const scoreOf=(r:ERPRecord,text:string)=>r.id===oldLabel(text)?1:searchScore(r,text);
 const named=['customers','products','racks','employees'];
 let local=$derived.by(()=>{const text=q.trim(),t=text.toLowerCase();if(!t)return [];
  // Only the metal the app works in: one metal's records never show in another.
  // Spelling is forgiven for what has a name (parties, products, racks); bills and other documents match by every word.
  return store.view.map(r=>({r,s:named.includes(r.kind)?scoreOf(r,text):r.id===oldLabel(text)||searchRank(r,t)<3?1:0})).filter(x=>x.s>=0.4).sort((a,b)=>b.s-a.s||searchRank(a.r,t)-searchRank(b.r,t)).map(x=>x.r)});
 const hitOf=(r:ERPRecord):Hit=>{const doc=documents.includes(r.kind);
  return {key:r.id,group:kindLabels[r.kind].many,title:doc?r.code:r.name||r.code,code:r.code,href:`/${kindPath(r.kind)}/${r.id}`,icon:icons[`/${kindPath(r.kind)}`]??Search,metal:metalKinds.includes(r.kind)?r.metal:undefined,score:scoreOf(r,q.trim()),
   sub:(doc?[r.customerName,dateLabel(r.date),r.amountPaise?money(r.amountPaise):'']:[r.code,r.qrCode&&r.qrCode!==r.code?`QR ${r.qrCode}`:'',r.businessName,r.phones[0]]).filter(Boolean).join(' · ')}};
 let hits=$derived.by<Hit[]>(()=>{const t=q.trim().toLowerCase();if(!t)return pages.filter(p=>!p.key.startsWith('tab-')&&!p.key.startsWith('new-'));
  // Pages 60% near or nearer ("setings" finds Settings), nearest first.
  const parts=t.split(/\s+/),pageHits=pages.map(p=>({...p,group:'Pages',score:nearness(t,`${p.title} ${p.sub}`)})).filter(p=>p.score>=0.6).sort((a,b)=>b.score-a.score).slice(0,6);
  // The app's own matches and the API's (its nearest too), nearest first; at most 6 of each kind.
  const seen=new Set<string>(),byKind=new Map<string,Hit[]>();
  const records=[...local,...found].filter(r=>!seen.has(r.id)&&!!seen.add(r.id)).map(hitOf).sort((a,b)=>(b.score??0)-(a.score??0));
  for(const h of records){const list=byKind.get(h.group)??[];if(list.length<6)list.push(h);byKind.set(h.group,list)}
  // Processes: a job (a product made for one customer) whose product, customer or steps hold every word opens its own page.
  const jobs:Hit[]=[];
  for(const p of store.view)if(p.kind==='products'&&p.processes?.length)for(const cid of new Set(p.processes.map(s=>s.customerId??''))){
   const steps=p.processes.filter(s=>(s.customerId??'')===cid),who=cid===selfCustomer?selfLabel:cid?store.records.find(x=>x.kind==='customers'&&x.id===cid)?.name??'':'For stock';
   if(jobs.length<6&&parts.every(w=>`${p.name} ${p.code} ${who} ${steps.map(s=>`${s.name} ${s.code}`).join(' ')}`.toLowerCase().includes(w)))jobs.push({key:`job-${p.id}-${cid}`,group:'Processes',title:p.name,sub:[who,steps.map(s=>s.name).join(' → ')].filter(Boolean).join(' · '),href:processHref(p.id,cid),icon:Workflow,metal:p.metal})}
  if(jobs.length)byKind.set('processes',jobs);
  // Groups in the order of their nearest hit (pages first among equals). A record and a page never share a key, but keep each
  // key once whatever the lists hold.
  const best=(list:Hit[])=>Math.max(...list.map(h=>h.score??1));
  const groups=[pageHits,...byKind.values()].filter(g=>g.length).sort((a,b)=>best(b)-best(a));
  return groups.flat().filter((h,i,all)=>all.findIndex(x=>x.key===h.key)===i)});
 // Results 60% near or nearer show in full, and always the nearest of all; the rest are dimmed until pointed at (v1.75).
 let faint=$derived(q.trim()?faintScores(hits.map(h=>h.score??1)):hits.map(()=>false));
 $effect(()=>{const t=q.trim();if(!t){found=[];return}const timer=setTimeout(()=>store.search(t).then(r=>{if(q.trim()===t)found=r.slice(0,12)}).catch(()=>found=[]),250);return()=>clearTimeout(timer)});
 $effect(()=>{if(!open)scanning=false});
 // The box opens with the rows that fit in it; the rest are added once it stands (v2.13), so it is there the moment it is asked for.
 let rows=$state(12);
 $effect(()=>{const on=open,t=setTimeout(()=>rows=on?Infinity:12,on?170:400);return()=>clearTimeout(t)});
 // Autocomplete as you type (v1.84), as Spotlight does: the rest of a result's name (or code) that begins with what is typed
 // stands greyed after the caret; Tab, → or End takes it. Only the row the keyboard is on is offered, so the grey letters name
 // what is highlighted and a passing mouse does not change them (v1.86). Only while the caret is at the end and the text fits
 // the box, so the grey letters always sit right after the typed ones. Nothing is offered once the text is a result's whole
 // name or code: a scanner that ends a code with Tab must not turn PRD-1 into PRD-10. None on touch screens: the results are
 // right there to tap. The grey field holds only the letters not typed yet, after an unseen copy of the typed ones that sets
 // where it starts. It is a field like the real one, so both set their letters on the same line in every browser (text in a
 // div sat a pixel high).
 let box=$state<HTMLInputElement|null>(null);let tail=$state(false);let keyed=$state(0);
 const touch=matchMedia('(pointer: coarse)').matches;
 const place=()=>{const el=box;tail=!!el&&el.selectionStart===el.value.length&&el.selectionEnd===el.value.length&&el.scrollWidth<=el.clientWidth+1};
 let whole=$derived.by(()=>{const t=q.toLowerCase();if(touch||!t.trim()||!tail)return '';
  const named=(h:Hit)=>[h.title,h.code??''];
  if(hits.some(h=>named(h).some(n=>n.toLowerCase()===t.trim())))return '';
  const h=hits[keyed];return (h?named(h):[]).find(n=>n.length>q.length&&n.slice(0,q.length).toLowerCase()===t)??''});
 async function complete(){if(!whole)return;q=whole;active=keyed=0;await tick();box?.focus();box?.setSelectionRange(q.length,q.length);place()}
 function choose(h:Hit){open=false;q='';found=[];go(h.href)}
 function key(e:KeyboardEvent){
  if(whole&&!e.isComposing&&!e.shiftKey&&!e.ctrlKey&&!e.altKey&&!e.metaKey&&(e.key==='Tab'||e.key==='ArrowRight'||e.key==='End')){e.preventDefault();void complete()}
  else if((e.key==='ArrowDown'||e.key==='ArrowUp')&&hits.length){e.preventDefault();active=keyed=(active+(e.key==='ArrowDown'?1:-1)+hits.length)%hits.length;document.getElementById(`hit-${active}`)?.scrollIntoView({block:'nearest'})}
  // A scanner types a label's code and Enter: the label opens, not the nearest match.
  else if(e.key==='Enter'){e.preventDefault();const t=q.trim();if(readLabelCode(t).base!==t||!hits[active])void lookup(t);else choose(hits[active])}
 }
 // Scanners and the camera hand over the QR value: an exact product or rack match opens straight away. A product label's code
 // (PRD-0007*T91.6, as a touch's QR code or Generate barcodes writes it) opens the product with that touch alone (?touch=).
 async function lookup(text:string){if(!text)return;const old=oldLabel(text),same=(r:ERPRecord)=>r.id===old||r.qrCode===text||r.code===text;
  const label=readLabelCode(text),base=label.base;
  if(base!==text){const own=(r:ERPRecord)=>r.kind==='products'&&(r.qrCode===base||r.code===base);
   const p=store.view.find(own)??store.records.find(own)??(await store.search(base).catch(()=>[] as ERPRecord[])).find(own);
   if(p){open=false;q='';found=[];go(`/products/${p.id}${label.touchBps?`?touch=${label.touchBps}`:''}`);return}}
  const exact=local.find(same)??(await store.search(text).catch(e=>{toast.error((e as Error).message);return [] as ERPRecord[]})).find(same);if(exact)choose(hitOf(exact))}
 function scanned(text:string){scanning=false;tail=false;q=text;active=keyed=0;void lookup(text)}
</script>

<Dialog.Root bind:open><Dialog.Content data-quick class="gap-3 sm:max-w-2xl"><Dialog.Header><Dialog.Title>Search</Dialog.Title><Dialog.Description>Pages, settings, customers, products, racks, invoices and every other record, in both metals. Scan a QR label to open it.</Dialog.Description></Dialog.Header>
 <div class="flex gap-2"><div class="relative flex-1">
  {#if whole}<div class="pointer-events-none absolute inset-0 flex overflow-hidden rounded-md border-x border-transparent bg-white pr-2.5 pl-8 text-base md:text-sm" translate="no" aria-hidden="true"><span class="invisible shrink-0 whitespace-pre">{q}</span><Input class="text-muted-foreground/70 flex-1 rounded-none border-x-0 border-transparent px-0 shadow-none" value={whole.slice(q.length)} readonly tabindex={-1}/></div>{/if}
  <Search class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"/><Input class="relative pl-8" style={whole?'background-color:transparent !important':undefined} aria-label="Search everything" aria-autocomplete="inline" autocomplete="off" autocapitalize="none" spellcheck={false} placeholder="Page, name, code, QR code, phone, GSTIN…" bind:value={q} bind:ref={box} oninput={()=>{active=keyed=0;place()}} onkeydown={key} onkeyup={place} onclick={place} onfocus={place}/></div><Button variant="outline" onclick={()=>scanning=!scanning}><ScanLine data-icon="inline-start"/>{scanning?'Stop':'Scan'}</Button></div>
 {#if scanning}{#await import('./QrScanner.svelte') then { default: QrScanner }}<QrScanner onscan={scanned}/>{/await}{/if}
 <ul class="-mx-2 grid max-h-[55vh] content-start gap-0.5 overflow-y-auto px-2" aria-label="Results">
  {#each hits.slice(0,rows) as h,i (h.key)}
   {#if i===0||hits[i-1].group!==h.group}<li class="label px-2 pt-2 pb-1 font-medium tracking-wide uppercase">{h.group}</li>{/if}
   <li id={`hit-${i}`}><button type="button" class={['flex w-full items-center gap-3 rounded-md px-2 py-1.5 text-left transition-opacity',i===active?'bg-muted':'hover:bg-muted',faint[i]&&i!==active&&'opacity-50 hover:opacity-100']} aria-current={i===active?'true':undefined} onmousemove={()=>active=i} onclick={()=>choose(h)}>
    <span class="grid size-8 shrink-0 place-items-center rounded-md border bg-white"><h.icon class="size-4"/></span>
    <span class="min-w-0 flex-1"><span class="block truncate font-medium">{h.title}</span>{#if h.sub}<span class="label block truncate">{h.sub}</span>{/if}</span>
    {#if q.trim()&&h.score!==undefined&&h.score<1}<span class="label shrink-0 tabular-nums" title="How near this is to what you typed">{Math.round(h.score*100)}%</span>{/if}
    {#if h.metal}<span class="label flex shrink-0 items-center gap-1.5"><span class={['metal-dot',h.metal.toLowerCase()]}></span>{h.metal}</span>{/if}
    <CornerDownLeft class="text-muted-foreground size-4 shrink-0 {i===active?'':'invisible'}"/>
   </button></li>
  {:else}{#if q.trim()}<li class="label px-2 py-8 text-center">Nothing matches “{q.trim()}”.</li>{/if}{/each}
 </ul>
 <p class="label hidden gap-4 border-t pt-3 sm:flex">{#if !touch}<span>Tab complete</span>{/if}<span>↑ ↓ move</span><span>Enter open</span><span>Esc close</span></p>
</Dialog.Content></Dialog.Root>
