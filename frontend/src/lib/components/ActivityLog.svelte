<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { Search, Download, Eye, Copy } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { Audit } from '$lib/types';
 import { api } from '$lib/api';
 import TableMenu from './TableMenu.svelte';
 let { events, live, canRead }: {events:Audit[];live:boolean;canRead:boolean}=$props();
 let query=$state('');let selected=$state<Audit|null>(null);let open=$state(false);let page=$state(1);let busy=$state(false);let total=$state(0);let error=$state('');let remote=$state<Audit[]>([]);
 let source=$derived(live?remote:events);
 let filtered=$derived(source.filter(x=>`${x.actor} ${x.actorEmail||''} ${x.action} ${x.entity||''} ${x.detail} ${x.recordId}`.toLowerCase().includes(query.toLowerCase())));
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit',second:'2-digit'}).format(new Date(at));
 const value=(v:unknown)=>v===undefined?'—':v===null?'—':typeof v==='object'?JSON.stringify(v,null,2):String(v);
 // The API sends 15 entries a page unless asked for more.
 const pageRows=15;
 async function load(p:number){busy=true;error='';try{const result=await api<{data:Audit[];total:number}>(`/audit?page=${p}`);remote=result.data;total=result.total??result.data.length;page=p}catch(e){error=(e as Error).message}finally{busy=false}}
 $effect(()=>{if(live&&canRead)void load(1)});
 // The list leaves out each entry's full record before and after; opening one reads them.
 async function show(event:Audit){selected=event;open=true;try{const {data}=await api<{data:Audit}>(`/audit/${event.id}`);if(selected?.id===event.id)selected=data}catch{/* the changed fields still show */}}
 // Right-click an entry (long-press on a phone) to open it or copy its record ID.
 const menu=(x:Audit)=>[{label:'View details',icon:Eye,run:()=>show(x)},!!x.recordId&&{label:'Copy record ID',icon:Copy,run:()=>navigator.clipboard.writeText(x.recordId).then(()=>toast.success('Copied'),()=>toast.error('Copying is blocked in this browser'))}];
 function exportCSV(){const rows=[['Time','User ID','Name','Email','Role','Action','Entity','Record ID','Details','IP','Changes'],...filtered.map(x=>[x.at,x.actorId||'',x.actor,x.actorEmail||'',x.actorRole||'',x.action,x.entity||'',x.recordId,x.detail,x.ip||'',JSON.stringify(x.changes||[])])];const cell=(s:string)=>'"'+(/^[=+@\-\t\r]/.test(s)?"'":'')+s.replaceAll('"','""')+'"';const url=URL.createObjectURL(new Blob([String.fromCharCode(0xfeff)+rows.map(r=>r.map(cell).join(',')).join('\r\n')],{type:'text/csv;charset=utf-8'}));const a=document.createElement('a');a.href=url;a.download='AnnexOne-activity-log.csv';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)}
</script>
{#if !canRead}<p>Only the company owner and administrators can view the activity log.</p>{:else}
<p class="label mb-4 max-w-3xl">Every change is saved with who made it, when, and which fields changed from what to what. The whole record before and after stays on the server and is not sent to the browser. Deleted records stay in the database, marked deleted.</p>
<div class="flex flex-wrap items-center gap-2">
 <div class="relative min-w-56 flex-1"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search activity" bind:value={query} placeholder="Search by user, action or reference…"/></div>
 <Button variant="outline" onclick={exportCSV}><Download data-icon="inline-start"/>Export</Button>
</div>
{#if error}<p class="mt-2 text-destructive" role="alert">{error}</p>{/if}
<TableMenu rows={filtered} {menu} class="mt-4 overflow-x-auto rounded-lg border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Time</th><th>User</th><th>Action</th><th>Record</th></tr></thead><tbody>
 {#each filtered as event,i (event.id)}<tr data-menu={i}><td class="whitespace-nowrap">{when(event.at)}</td><td>{event.actor}<div class="label">{event.actorEmail||event.actorRole||''}</div></td><td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={()=>show(event)}>{event.action}</Button></td><td>{event.detail}<div class="label">{event.entity||''}</div></td></tr>{:else}<tr><td colspan="4" class="label">{busy?'Loading…':'No activity matches.'}</td></tr>{/each}
</tbody></Table.Root></TableMenu>
<div class="mt-3 flex items-center justify-between gap-2"><span class="label">{live?`${total} events · page ${page}`:`${filtered.length} events`}</span>{#if live}<div class="flex gap-2"><Button variant="outline" size="sm" disabled={busy||page===1} onclick={()=>load(page-1)}>Previous</Button><Button variant="outline" size="sm" disabled={busy||page*pageRows>=total} onclick={()=>load(page+1)}>Next</Button></div>{/if}</div>
{/if}
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl"><Dialog.Header><Dialog.Title>{selected?.action}</Dialog.Title><Dialog.Description>{selected?.detail}</Dialog.Description></Dialog.Header>{#if selected}
 <dl class="facts"><div><dt>User</dt><dd>{selected.actor} {selected.actorEmail?`(${selected.actorEmail})`:''}</dd></div><div><dt>Role</dt><dd>{selected.actorRole||'—'}</dd></div><div><dt>Time</dt><dd>{when(selected.at)}</dd></div><div><dt>Record</dt><dd class="break-all">{selected.entity||'record'} / {selected.recordId||'—'}</dd></div><div><dt>IP address</dt><dd>{selected.ip||'—'}</dd></div></dl>
 <h3 class="font-semibold">Changed fields</h3>
 {#if selected.changes?.length}<div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Field</th><th>Before</th><th>After</th></tr></thead><tbody>{#each selected.changes as change}<tr><td><code>{change.field}</code></td><td><pre class="max-w-xs text-xs whitespace-pre-wrap break-all">{value(change.before)}</pre></td><td><pre class="max-w-xs text-xs whitespace-pre-wrap break-all">{value(change.after)}</pre></td></tr>{/each}</tbody></Table.Root></div>{:else}<p class="label">No field changes were recorded for this event.</p>{/if}
 <p class="label">Passwords, session tokens and other secrets are never stored in the log.</p>
{/if}</Dialog.Content></Dialog.Root>
