<script lang="ts">
 import { CornerDownLeft, Plus, ScanLine, Search, Workflow } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { go } from '$lib/router.svelte';
 import { menu, apps, settingsTabsFor, searchPages, type MenuItem } from '$lib/menu';
 import { canWrite, dateLabel, faintRanks, kindLabels, kindPath, kinds, metalKinds, money, processHref, searchRank, searchWords, selfCustomer, selfLabel, type ERPRecord, type User } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { readLabelCode } from '$lib/scan';
 // Search everything: pages, settings tabs, "New …" shortcuts, and every record of both metals. Records the app holds match at
 // once; the API's spelling-tolerant vector search adds what that misses. Arrow keys move, Enter opens, a scanned QR opens its record.
 let {store,user,open=$bindable(false)}:{store:WorkspaceStore;user:User;open?:boolean}=$props();
 // rank: how near the hit is to what was typed (searchRank: 0 nearest … 3 spelling-tolerant only).
 type Hit={key:string;group:string;title:string;sub:string;href:string;icon:MenuItem['icon'];metal?:string;rank?:number};
 let q=$state('');let found=$state<ERPRecord[]>([]);let scanning=$state(false);let active=$state(0);
 // The sidebar's pages and those on More apps.
 let sections=$derived([...menu(user),...apps(user)]);
 let icons=$derived(Object.fromEntries((sections??[]).flatMap(s=>s?.items??[]).map(i=>[i.href,i.icon])) as Record<string,MenuItem['icon']>);
 // Every page, settings tab and new record this person can open; a kind they cannot see has no menu icon, so it drops out. A page both the
 // sidebar and More apps list (AI insights) comes once: the results are a keyed list, and a key twice stops it from opening at all.
 let pages=$derived<Hit[]>([
  ...(sections??[]).flatMap(s=>(s?.items??[]).map(i=>({key:i.href,group:s.title||'Go to',title:i.label,sub:s.title,href:i.href,icon:i.icon}))),
  ...searchPages.map(i=>({key:i.href,group:i.section,title:i.label,sub:i.section,href:i.href,icon:i.icon})),
  ...settingsTabsFor(user).map(([v,label,icon])=>({key:`tab-${v}`,group:'Settings',title:label,sub:'Settings',href:`/settings?tab=${v}`,icon})),
  ...kinds.filter(k=>canWrite(user.role,k)&&icons[`/${kindPath(k)}`]).map(k=>({key:`new-${k}`,group:'New',title:`New ${kindLabels[k].one.toLowerCase()}`,sub:kindLabels[k].many,href:`/${kindPath(k)}/new`,icon:Plus})),
 ].filter((h,i,all)=>all.findIndex(x=>x.key===h.key)===i));
 const documents=['invoices','retail','estimates','orders','payments','expenses','commodities','works','wages'];
 const words=searchWords;
 // Labels printed before QR codes were editable hold "annexprime:v1:<company>:<record id>".
 const oldLabel=(text:string)=>/^annexprime:v1:[^:]+:(.+)$/.exec(text)?.[1];
 // Best first: an exact code, QR or old label, then names starting with what was typed, then anything holding every word.
 let local=$derived.by(()=>{const text=q.trim(),t=text.toLowerCase();if(!t)return [];const old=oldLabel(text),parts=t.split(/\s+/);
  const rank=(r:ERPRecord)=>r.id===old||r.code.toLowerCase()===t||r.qrCode.toLowerCase()===t?0:!parts.every(p=>words(r).includes(p))?-1:(r.name||r.customerName).toLowerCase().startsWith(t)?1:2;
  // Only the metal the app works in: one metal's records never show in another.
  return store.view.map(r=>({r,n:rank(r)})).filter(x=>x.n>=0).sort((a,b)=>a.n-b.n).map(x=>x.r)});
 const hitOf=(r:ERPRecord):Hit=>{const doc=documents.includes(r.kind);
  return {key:r.id,group:kindLabels[r.kind].many,title:doc?r.code:r.name||r.code,href:`/${kindPath(r.kind)}/${r.id}`,icon:icons[`/${kindPath(r.kind)}`]??Search,metal:metalKinds.includes(r.kind)?r.metal:undefined,rank:searchRank(r,q),
   sub:(doc?[r.customerName,dateLabel(r.date),r.amountPaise?money(r.amountPaise):'']:[r.code,r.qrCode&&r.qrCode!==r.code?`QR ${r.qrCode}`:'',r.businessName,r.phones[0]]).filter(Boolean).join(' · ')}};
 let hits=$derived.by<Hit[]>(()=>{const t=q.trim().toLowerCase();if(!t)return pages.filter(p=>!p.key.startsWith('tab-')&&!p.key.startsWith('new-'));
  const parts=t.split(/\s+/),pageHits=pages.filter(p=>parts.every(w=>`${p.title} ${p.sub}`.toLowerCase().includes(w))).slice(0,6).map(p=>({...p,group:'Pages',rank:p.title.toLowerCase().startsWith(t)?1:2}));
  // At most 6 of each kind, kinds in the order of their best match.
  const seen=new Set<string>(),byKind=new Map<string,Hit[]>();
  for(const r of [...local,...found]){if(seen.has(r.id))continue;seen.add(r.id);const list=byKind.get(r.kind)??[];if(list.length<6)list.push(hitOf(r));byKind.set(r.kind,list)}
  // Processes: a job (a product made for one customer) whose product, customer or steps hold every word opens its own page.
  const jobs:Hit[]=[];
  for(const p of store.view)if(p.kind==='products'&&p.processes?.length)for(const cid of new Set(p.processes.map(s=>s.customerId??''))){
   const steps=p.processes.filter(s=>(s.customerId??'')===cid),who=cid===selfCustomer?selfLabel:cid?store.records.find(x=>x.kind==='customers'&&x.id===cid)?.name??'':'For stock';
   if(jobs.length<6&&parts.every(w=>`${p.name} ${p.code} ${who} ${steps.map(s=>`${s.name} ${s.code}`).join(' ')}`.toLowerCase().includes(w)))jobs.push({key:`job-${p.id}-${cid}`,group:'Processes',title:p.name,sub:[who,steps.map(s=>s.name).join(' → ')].filter(Boolean).join(' · '),href:processHref(p.id,cid),icon:Workflow,metal:p.metal})}
  if(jobs.length)byKind.set('processes',jobs);
  // A record and a page never share a key, but keep each key once whatever the lists hold.
  return [...pageHits,...[...byKind.values()].flat()].filter((h,i,all)=>all.findIndex(x=>x.key===h.key)===i)});
 // The nearest results show in full; the rest are dimmed until pointed at (v1.72).
 let faint=$derived(q.trim()?faintRanks(hits.map(h=>h.rank??2)):hits.map(()=>false));
 $effect(()=>{const t=q.trim();if(!t){found=[];return}const timer=setTimeout(()=>store.search(t).then(r=>{if(q.trim()===t)found=r.slice(0,12)}).catch(()=>found=[]),250);return()=>clearTimeout(timer)});
 $effect(()=>{if(!open)scanning=false});
 function choose(h:Hit){open=false;q='';found=[];go(h.href)}
 function key(e:KeyboardEvent){
  if((e.key==='ArrowDown'||e.key==='ArrowUp')&&hits.length){e.preventDefault();active=(active+(e.key==='ArrowDown'?1:-1)+hits.length)%hits.length;document.getElementById(`hit-${active}`)?.scrollIntoView({block:'nearest'})}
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
 function scanned(text:string){scanning=false;q=text;active=0;void lookup(text)}
</script>

<Dialog.Root bind:open><Dialog.Content class="gap-3 sm:max-w-2xl"><Dialog.Header><Dialog.Title>Search</Dialog.Title><Dialog.Description>Pages, settings, customers, products, racks, invoices and every other record, in both metals. Scan a QR label to open it.</Dialog.Description></Dialog.Header>
 <div class="flex gap-2"><div class="relative flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search everything" placeholder="Page, name, code, QR code, phone, GSTIN…" bind:value={q} oninput={()=>active=0} onkeydown={key}/></div><Button variant="outline" onclick={()=>scanning=!scanning}><ScanLine data-icon="inline-start"/>{scanning?'Stop':'Scan'}</Button></div>
 {#if scanning}{#await import('./QrScanner.svelte') then { default: QrScanner }}<QrScanner onscan={scanned}/>{/await}{/if}
 <ul class="-mx-2 grid max-h-[55vh] content-start gap-0.5 overflow-y-auto px-2" aria-label="Results">
  {#each hits as h,i (h.key)}
   {#if i===0||hits[i-1].group!==h.group}<li class="label px-2 pt-2 pb-1 font-medium tracking-wide uppercase">{h.group}</li>{/if}
   <li id={`hit-${i}`}><button type="button" class={['flex w-full items-center gap-3 rounded-md px-2 py-1.5 text-left transition-opacity',i===active?'bg-muted':'hover:bg-muted',faint[i]&&i!==active&&'opacity-50 hover:opacity-100']} aria-current={i===active?'true':undefined} onmousemove={()=>active=i} onclick={()=>choose(h)}>
    <span class="grid size-8 shrink-0 place-items-center rounded-md border bg-white"><h.icon class="size-4"/></span>
    <span class="min-w-0 flex-1"><span class="block truncate font-medium">{h.title}</span>{#if h.sub}<span class="label block truncate">{h.sub}</span>{/if}</span>
    {#if h.metal}<span class="label flex shrink-0 items-center gap-1.5"><span class={['metal-dot',h.metal.toLowerCase()]}></span>{h.metal}</span>{/if}
    <CornerDownLeft class="text-muted-foreground size-4 shrink-0 {i===active?'':'invisible'}"/>
   </button></li>
  {:else}{#if q.trim()}<li class="label px-2 py-8 text-center">Nothing matches “{q.trim()}”.</li>{/if}{/each}
 </ul>
 <p class="label hidden gap-4 border-t pt-3 sm:flex"><span>↑ ↓ move</span><span>Enter open</span><span>Esc close</span></p>
</Dialog.Content></Dialog.Root>
