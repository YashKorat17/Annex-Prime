<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { Search, Send } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import Status from './Status.svelte';
 import { answerProblem, rootProblems, setProblemStatus } from '$lib/root';
 import { dateLabel, problemTopics, whenLabel, type Problem } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Problem reports from every company (Report a problem on Customer care), waiting ones first. An answer reaches the company as a
 // notification and the reporter by email; they read and answer it under Customer care → Problems.
 let {store,locked}:{store:WorkspaceStore;locked:(e:unknown)=>boolean}=$props();
 let rows=$state<Problem[]>([]);let status=$state('waiting');let q=$state('');let loading=$state(true);let busy=$state(false);
 let openId=$state('');let answer=$state('');
 let problem=$derived(rows.find(p=>p.id===openId));
 async function load(){loading=true;try{rows=await rootProblems(status,q.trim())}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{loading=false}}
 $effect(()=>{void store.changes.root;untrack(()=>void load())});
 let timer:ReturnType<typeof setTimeout>|undefined;
 function search(){clearTimeout(timer);timer=setTimeout(()=>void load(),300)}
 // The changed report replaces its row, so the dialog shows the answer at once.
 const put=(p:Problem)=>{rows=rows.map(x=>x.id===p.id?p:x)};
 async function send(e:SubmitEvent){e.preventDefault();if(!problem)return;busy=true;try{const r=await answerProblem(problem.id,answer.trim());put(r.data);answer='';toast.success(r.message)}catch(err){if(!locked(err))toast.error((err as Error).message)}finally{busy=false}}
 async function mark(p:Problem,st:Problem['status']){busy=true;try{const r=await setProblemStatus(p.id,st);put(r.data);toast.success(r.message)}catch(err){if(!locked(err))toast.error((err as Error).message)}finally{busy=false}}
</script>

<div class="grid gap-3">
 <div class="flex flex-wrap items-center gap-2">
  <label class="relative min-w-60 flex-1"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><span class="sr-only">Search reports</span><Input class="pl-8" bind:value={q} oninput={search} placeholder="Code, company, person or words in the report"/></label>
  <NativeSelect class="w-44" aria-label="Show" bind:value={status} onchange={()=>void load()}><option value="waiting">Waiting</option><option value="open">Open</option><option value="working">In progress</option><option value="resolved">Resolved</option><option value="">Every report</option></NativeSelect>
 </div>
 <div class="overflow-x-auto rounded-lg border px-2">{#if rows.length}<Table.Root class="data-table w-full"><thead><tr><th>Report</th><th>Company</th><th>From</th><th>About</th><th>Date</th><th>Status</th></tr></thead><tbody>
  {#each rows as p (p.id)}<tr><td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={()=>{openId=p.id;answer=''}}>{p.code}</Button>{#if p.page}<div class="label">{p.page}</div>{/if}</td><td><div>{p.company}</div><div class="label">{p.slug}</div></td><td><div>{p.by}</div><div class="label">{p.email}</div></td><td>{problemTopics[p.topic]||p.topic}</td><td class="whitespace-nowrap">{dateLabel(p.createdAt)}</td><td><Status value={p.status}/></td></tr>{/each}
 </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">{loading?'Loading…':'No reports here.'}</p>{/if}</div>
</div>

<Dialog.Root open={!!problem} onOpenChange={o=>{if(!o)openId=''}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl">{#if problem}{const p=$derived(problem)}
 <Dialog.Header><Dialog.Title>{p.code} · {p.company}</Dialog.Title><Dialog.Description>{problemTopics[p.topic]||p.topic} · {p.by}, {p.email} · {p.device}{p.version?`, AnnexOne ${p.version}`:''}{p.page?` · ${p.page}`:''}</Dialog.Description></Dialog.Header>
 <ul class="grid gap-2">{#each p.messages??[] as m (m.id)}<li class={['grid max-w-[85%] gap-0.5 rounded-lg px-3 py-2',m.from==='root'?'justify-self-end bg-black text-white':'justify-self-start bg-muted']}><p class="whitespace-pre-wrap break-words" translate="no">{m.text}</p><span class={['text-xs',m.from==='root'?'text-white/70':'text-muted-foreground']}>{m.by} · {whenLabel(m.at)}</span></li>{/each}</ul>
 <form class="grid gap-2" onsubmit={send}><label class="field"><span class="label">Your answer, emailed to {p.email} and shown on their Customer care</span><Textarea bind:value={answer} rows={4} required minlength={2} maxlength={3000}/></label>
  <div class="flex flex-wrap justify-between gap-2"><NativeSelect class="w-40" aria-label="Status" value={p.status} disabled={busy} onchange={e=>mark(p,e.currentTarget.value as Problem['status'])}><option value="open">Open</option><option value="working">In progress</option><option value="resolved">Resolved</option></NativeSelect><Button type="submit" disabled={busy||answer.trim().length<2}><Send data-icon="inline-start"/>{busy?'Sending…':'Send answer'}</Button></div></form>
{/if}</Dialog.Content></Dialog.Root>
