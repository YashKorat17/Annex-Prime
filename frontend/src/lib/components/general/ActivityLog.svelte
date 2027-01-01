<script lang="ts">
 import { untrack } from 'svelte';
 import * as Table from '$lib/components/ui/table';
 import { Search, Download, Eye, Copy } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import { latency, type Audit, type RequestLog } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 import { api } from '$lib/api';
 import TableMenu from './TableMenu.svelte';
 import { downloading, saveFile } from '$lib/waiting.svelte';
 let { canRead }: {canRead:boolean}=$props();
 // Come back to (Back), the log stands at the page it was left at.
 const memory=pageMemory<{query:string;page:number;view:'changes'|'requests';remote:Audit[];more:boolean}>('activity'),was=memory.was;
 let query=$state(was?.query??'');let selected=$state<Audit|null>(null);let open=$state(false);let page=$state(was?.page??1);let busy=$state(false);let more=$state(was?.more??false);let error=$state('');let remote=$state.raw<Audit[]>(was?.remote??[]);
 // Changes (the activity log) or Requests (every request with its latency, v1.72).
 let view=$state<'changes'|'requests'>(was?.view??'changes');
 $effect(()=>memory.keep({query,page,view,remote,more}));
 let filtered=$derived(remote.filter(x=>`${x.actor} ${x.actorEmail||''} ${x.action} ${x.entity||''} ${x.detail} ${x.recordId}`.toLowerCase().includes(query.toLowerCase())));
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit',second:'2-digit'}).format(new Date(at));
 const value=(v:unknown)=>v===undefined?'—':v===null?'—':typeof v==='object'?JSON.stringify(v,null,2):String(v);
 // The API sends 15 entries a page unless asked for more.
 const pageRows=15;
 // more: the API has entries past this page (it reads only up to the page asked, not the whole log).
 async function load(p:number){busy=true;error='';try{const result=await api<{data:Audit[];total:number;more?:boolean}>(`/audit?page=${p}`);remote=result.data;more=result.more??p*pageRows<(result.total??0);page=p}catch(e){error=(e as Error).message}finally{busy=false}}
 $effect(()=>{if(canRead)untrack(()=>void load(page))});
 // Requests: 50 a page, newest first; each next page starts before the last one listed, and the pages seen are kept to go back.
 type ReqPage={rows:RequestLog[];next:{before:number;beforeId:string}|null};
 let reqs=$state<RequestLog[]>([]);let reqNext=$state<ReqPage['next']>(null);let reqStack=$state<string[]>([]);let reqBusy=$state(false);let reqError=$state('');
 async function loadRequests(after:string,back=false){reqBusy=true;reqError='';try{const r=await api<{data:ReqPage}>(`/requests?limit=50${after}`);reqs=r.data.rows;reqNext=r.data.next;reqStack=back?reqStack.slice(0,-1):[...reqStack,after]}catch(e){reqError=(e as Error).message}finally{reqBusy=false}}
 $effect(()=>{if(view==='requests'&&canRead&&!reqStack.length)void loadRequests('')});
 const nextAfter=(n:NonNullable<ReqPage['next']>)=>`&before=${n.before}&beforeId=${encodeURIComponent(n.beforeId)}`;
 let reqShown=$derived(reqs.filter(x=>`${x.actor??''} ${x.actorRole??''} ${x.method} ${x.path} ${x.status} ${x.ip??''}`.toLowerCase().includes(query.toLowerCase())));
 // A slow request stands out: amber past half a second, red past two.
 const slow=(ms:number)=>ms>=2000?'text-red-700 font-medium':ms>=500?'text-amber-700':'';
 // Of a latency, what went by before the whole request had come in over the internet: a slow line shows there, not on the server.
 const waited=(ms?:number)=>ms&&ms>=50?`${latency(ms)} on the line`:'';
 // The list leaves out each entry's full record before and after; opening one reads them.
 async function show(event:Audit){selected=event;open=true;try{const {data}=await api<{data:Audit}>(`/audit/${event.id}`);if(selected?.id===event.id)selected=data}catch{/* the changed fields still show */}}
 // Right-click an entry (long-press on a phone) to open it or copy its record ID.
 const menu=(x:Audit)=>[{label:'View details',icon:Eye,run:()=>show(x)},!!x.recordId&&{label:'Copy record ID',icon:Copy,run:()=>navigator.clipboard.writeText(x.recordId).then(()=>toast.success('Copied'),()=>toast.error('Copying is blocked in this browser'))}];
 const exportCSV=()=>downloading('activity-log',async()=>{const rows=[['Time','User ID','Name','Email','Role','Action','Entity','Record ID','Details','IP','Latency (ms)','Of it, on the line (ms)','Changes'],...filtered.map(x=>[x.at,x.actorId||'',x.actor,x.actorEmail||'',x.actorRole||'',x.action,x.entity||'',x.recordId,x.detail,x.ip||'',String(x.ms??''),String(x.waitMs??''),JSON.stringify(x.changes||[])])];const cell=(s:string)=>'"'+(/^[=+@\-\t\r]/.test(s)?"'":'')+s.replaceAll('"','""')+'"';saveFile(new Blob([String.fromCharCode(0xfeff)+rows.map(r=>r.map(cell).join(',')).join('\r\n')],{type:'text/csv;charset=utf-8'}),'AnnexOne-activity-log.csv')});
</script>
{#if !canRead}<p>Only the company owner and administrators can view the activity log.</p>{:else}
<p class="label mb-4 max-w-3xl">Every change is saved with who made it, when, how long its request took (and how much of that was the internet line), and which fields changed from what to what. The whole record before and after stays on the server and is not sent to the browser. Deleted records stay in the database, marked deleted. Requests lists every request to AnnexOne, reads too, with its latency; the last 90 days show here.</p>
<Tabs.Root bind:value={view} class="mb-3"><Tabs.List aria-label="Activity log view"><Tabs.Trigger value="changes">Changes</Tabs.Trigger><Tabs.Trigger value="requests">Requests</Tabs.Trigger></Tabs.List></Tabs.Root>
<div class="flex flex-wrap items-center gap-2">
 <div class="relative min-w-56 flex-1"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search activity" bind:value={query} placeholder="Search by user, action or reference…"/></div>
 {#if view==='changes'}<Button variant="outline" onclick={exportCSV}><Download data-icon="inline-start"/>Export</Button>{/if}
</div>
{#if view==='changes'}
{#if error}<p class="mt-2 text-destructive" role="alert">{error}</p>{/if}
<TableMenu rows={filtered} {menu} class="mt-4 overflow-x-auto rounded-lg border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Time</th><th>User</th><th>Action</th><th>Record</th><th class="num">Latency</th></tr></thead><tbody>
 {#each filtered as event,i (event.id)}<tr data-menu={i}><td class="whitespace-nowrap">{when(event.at)}</td><td>{event.actor}<div class="label">{event.actorEmail||event.actorRole||''}</div></td><td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={()=>show(event)}>{event.action}</Button></td><td>{event.detail}<div class="label">{event.entity||''}</div></td><td class={['num whitespace-nowrap tabular-nums',slow(event.ms??0)]}>{event.ms?latency(event.ms):'—'}{#if waited(event.waitMs)}<div class="label">{waited(event.waitMs)}</div>{/if}</td></tr>{:else}<tr><td colspan="5" class="label">{busy?'Loading…':'No activity matches.'}</td></tr>{/each}
</tbody></Table.Root></TableMenu>
<div class="mt-3 flex items-center justify-between gap-2"><span class="label">Page {page} · {remote.length} events</span><div class="flex gap-2"><Button variant="outline" size="sm" disabled={busy||page===1} onclick={()=>load(page-1)}>Previous</Button><Button variant="outline" size="sm" disabled={busy||!more} onclick={()=>load(page+1)}>Next</Button></div></div>
{:else}
{#if reqError}<p class="mt-2 text-destructive" role="alert">{reqError}</p>{/if}
<!-- Phones: a line per request; wider screens: the table. -->
<ul class="mt-4 grid gap-2 md:hidden">{#each reqShown as x (x.id)}<li class="rounded-lg border p-3 text-sm"><div class="flex items-center justify-between gap-2"><span class="truncate font-medium"><span class="label mr-1">{x.method}</span>{x.path}</span><span class={['shrink-0 tabular-nums',slow(x.ms)]}>{latency(x.ms)}</span></div><div class="label mt-1">{when(x.at)} · {x.actor||'—'} · {x.status}{waited(x.waitMs)?` · ${waited(x.waitMs)}`:''}</div></li>{:else}<li class="label py-6 text-center">{reqBusy?'Loading…':'No requests match.'}</li>{/each}</ul>
<div class="mt-4 hidden overflow-x-auto rounded-lg border px-2 md:block"><Table.Root class="data-table w-full"><thead><tr><th>Time</th><th>User</th><th>Request</th><th>Status</th><th class="num">Latency</th><th>From</th></tr></thead><tbody>
 {#each reqShown as x (x.id)}<tr><td class="whitespace-nowrap">{when(x.at)}</td><td>{x.actor||'—'}<div class="label">{x.actorRole||''}</div></td><td class="max-w-md"><span class="label mr-1.5 font-mono text-xs">{x.method}</span><span class="break-all">{x.path}</span></td><td class={['tabular-nums',x.status>=500?'text-red-700 font-medium':x.status>=400?'text-amber-700':'']}>{x.status}</td><td class={['num whitespace-nowrap tabular-nums',slow(x.ms)]}>{latency(x.ms)}{#if waited(x.waitMs)}<div class="label">{waited(x.waitMs)}</div>{/if}</td><td class="label">{x.ip||''}</td></tr>{:else}<tr><td colspan="6" class="label">{reqBusy?'Loading…':'No requests match.'}</td></tr>{/each}
</tbody></Table.Root></div>
<div class="mt-3 flex items-center justify-between gap-2"><span class="label">Page {reqStack.length||1} · {reqs.length} requests</span><div class="flex gap-2"><Button variant="outline" size="sm" disabled={reqBusy||reqStack.length<2} onclick={()=>loadRequests(reqStack[reqStack.length-2],true)}>Previous</Button><Button variant="outline" size="sm" disabled={reqBusy||!reqNext} onclick={()=>reqNext&&loadRequests(nextAfter(reqNext))}>Next</Button></div></div>
{/if}
{/if}
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl"><Dialog.Header><Dialog.Title>{selected?.action}</Dialog.Title><Dialog.Description>{selected?.detail}</Dialog.Description></Dialog.Header>{#if selected}
 <dl class="facts"><div><dt>User</dt><dd>{selected.actor} {selected.actorEmail?`(${selected.actorEmail})`:''}</dd></div><div><dt>Role</dt><dd>{selected.actorRole||'—'}</dd></div><div><dt>Time</dt><dd>{when(selected.at)}</dd></div><div><dt>Record</dt><dd class="break-all">{selected.entity||'record'} / {selected.recordId||'—'}</dd></div><div><dt>IP address</dt><dd>{selected.ip||'—'}</dd></div><div><dt>Latency</dt><dd>{selected.ms?latency(selected.ms):'—'}{#if selected.ms&&waited(selected.waitMs)}<span class="label block">{latency(selected.waitMs)} waiting for the request to come in over the internet, {latency(Math.max(0,selected.ms-(selected.waitMs??0)))} on the server</span>{/if}</dd></div></dl>
 <h3 class="font-semibold">Changed fields</h3>
 {#if selected.changes?.length}<div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Field</th><th>Before</th><th>After</th></tr></thead><tbody>{#each selected.changes as change}<tr><td><code>{change.field}</code></td><td><pre class="max-w-xs text-xs whitespace-pre-wrap break-all">{value(change.before)}</pre></td><td><pre class="max-w-xs text-xs whitespace-pre-wrap break-all">{value(change.after)}</pre></td></tr>{/each}</tbody></Table.Root></div>{:else}<p class="label">No field changes were recorded for this event.</p>{/if}
 <p class="label">Passwords, session tokens and other secrets are never stored in the log.</p>
{/if}</Dialog.Content></Dialog.Root>
