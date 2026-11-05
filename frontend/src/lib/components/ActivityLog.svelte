<script lang="ts">
 import { Search, Download } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { Audit } from '$lib/types';
 import { api } from '$lib/api';
 let { events, live, canRead }: {events:Audit[];live:boolean;canRead:boolean}=$props();
 let query=$state('');let selected=$state<Audit|null>(null);let open=$state(false);let page=$state(1);let busy=$state(false);let total=$state(0);let error=$state('');let remote=$state<Audit[]>([]);
 let source=$derived(live?remote:events);
 let filtered=$derived(source.filter(x=>`${x.actor} ${x.actorEmail||''} ${x.action} ${x.entity||''} ${x.detail} ${x.recordId}`.toLowerCase().includes(query.toLowerCase())));
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit',second:'2-digit'}).format(new Date(at));
 const value=(v:unknown)=>v===undefined?'—':v===null?'—':typeof v==='object'?JSON.stringify(v,null,2):String(v);
 async function load(p:number){busy=true;error='';try{const result=await api<{data:Audit[];total:number}>(`/audit?page=${p}&limit=50`);remote=result.data;total=result.total??result.data.length;page=p}catch(e){error=(e as Error).message}finally{busy=false}}
 $effect(()=>{if(live&&canRead)void load(1)});
 // The list leaves out each entry's full record before and after; opening one reads them.
 async function show(event:Audit){selected=event;open=true;try{const {data}=await api<{data:Audit}>(`/audit/${event.id}`);if(selected?.id===event.id)selected=data}catch{/* the changed fields still show */}}
 function exportCSV(){const rows=[['Time','User ID','Name','Email','Role','Action','Entity','Record ID','Details','IP','Request ID','Changes'],...filtered.map(x=>[x.at,x.actorId||'',x.actor,x.actorEmail||'',x.actorRole||'',x.action,x.entity||'',x.recordId,x.detail,x.ip||'',x.requestId||'',JSON.stringify(x.changes||[])])];const cell=(s:string)=>'"'+(/^[=+@\-\t\r]/.test(s)?"'":'')+s.replaceAll('"','""')+'"';const url=URL.createObjectURL(new Blob([String.fromCharCode(0xfeff)+rows.map(r=>r.map(cell).join(',')).join('\r\n')],{type:'text/csv;charset=utf-8'}));const a=document.createElement('a');a.href=url;a.download='AnnexPrime-activity-log.csv';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)}
</script>
{#if !canRead}<p>Only the company owner and administrators can view the activity log.</p>{:else}
<p class="label mb-4 max-w-3xl">Every change is saved with who made it, when, and the record's values before and after. Deleted records stay in the database marked <code>is_delete: true</code>.</p>
<div class="flex flex-wrap items-center gap-2">
 <div class="relative min-w-56 flex-1"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search activity" bind:value={query} placeholder="Search by user, action or reference…"/></div>
 <Button variant="outline" onclick={exportCSV}><Download data-icon="inline-start"/>Export</Button>
</div>
{#if error}<p class="mt-2 text-destructive" role="alert">{error}</p>{/if}
<div class="mt-4 overflow-x-auto rounded-lg border px-2"><table class="data-table w-full"><thead><tr><th>Time</th><th>User</th><th>Action</th><th>Record</th></tr></thead><tbody>
 {#each filtered as event (event.id)}<tr><td class="whitespace-nowrap">{when(event.at)}</td><td>{event.actor}<div class="label">{event.actorEmail||event.actorRole||''}</div></td><td><button class="text-left font-medium hover:underline" onclick={()=>show(event)}>{event.action}</button></td><td>{event.detail}<div class="label">{event.entity||''}</div></td></tr>{:else}<tr><td colspan="4" class="label">{busy?'Loading…':'No activity matches.'}</td></tr>{/each}
</tbody></table></div>
<div class="mt-3 flex items-center justify-between gap-2"><span class="label">{live?`${total} events · page ${page}`:`${filtered.length} events`}</span>{#if live}<div class="flex gap-2"><Button variant="outline" size="sm" disabled={busy||page===1} onclick={()=>load(page-1)}>Previous</Button><Button variant="outline" size="sm" disabled={busy||page*50>=total} onclick={()=>load(page+1)}>Next</Button></div>{/if}</div>
{/if}
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl"><Dialog.Header><Dialog.Title>{selected?.action}</Dialog.Title><Dialog.Description>{selected?.detail}</Dialog.Description></Dialog.Header>{#if selected}
 <dl class="facts"><div><dt>User</dt><dd>{selected.actor} {selected.actorEmail?`(${selected.actorEmail})`:''}</dd></div><div><dt>Role</dt><dd>{selected.actorRole||'—'}</dd></div><div><dt>Time</dt><dd>{when(selected.at)}</dd></div><div><dt>Record</dt><dd class="break-all">{selected.entity||'record'} / {selected.recordId||'—'}</dd></div><div><dt>IP address</dt><dd>{selected.ip||'—'}</dd></div><div><dt>Request ID</dt><dd class="break-all">{selected.requestId||'—'}</dd></div></dl>
 <h3 class="font-semibold">Changed fields</h3>
 {#if selected.changes?.length}<div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>Field</th><th>Before</th><th>After</th></tr></thead><tbody>{#each selected.changes as change}<tr><td><code>{change.field}</code></td><td><pre class="max-w-xs text-xs whitespace-pre-wrap break-all">{value(change.before)}</pre></td><td><pre class="max-w-xs text-xs whitespace-pre-wrap break-all">{value(change.after)}</pre></td></tr>{/each}</tbody></table></div>{:else}<p class="label">No field changes were recorded for this event.</p>{/if}
 {#if selected.before&&Object.keys(selected.before).length}<details><summary class="cursor-pointer font-medium">Full record before</summary><pre class="mt-2 max-h-72 overflow-auto rounded-md bg-muted p-3 text-xs">{JSON.stringify(selected.before,null,2)}</pre></details>{/if}
 {#if selected.after&&Object.keys(selected.after).length}<details><summary class="cursor-pointer font-medium">Full record after</summary><pre class="mt-2 max-h-72 overflow-auto rounded-md bg-muted p-3 text-xs">{JSON.stringify(selected.after,null,2)}</pre></details>{/if}
 <p class="label">Passwords, session tokens and other secrets are never stored in the log.</p>
{/if}</Dialog.Content></Dialog.Root>
