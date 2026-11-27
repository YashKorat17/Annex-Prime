<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Copy, FolderOpen, MessageSquareWarning, Send, ShieldAlert } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import TableMenu from './TableMenu.svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import Status from './Status.svelte';
 import ReportProblem from './ReportProblem.svelte';
 import { route, go } from '$lib/router.svelte';
 import { canWrite, careTopics, dateLabel, hasFeature, problemTopics, safetyTopic, whenLabel, type Problem, type SafetyReport, type Ticket } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The team's side of customer care: reports from customers, answered here and read on their private page, and a safety report of what is open to the outside.
 // Problems: the company's own reports to AnnexOne (Report a problem), answered from AnnexOne's root console. Everyone signed in
 // reports one; the customers' side needs a role that answers customers and Customer care in the account's plan.
 let {store}:{store:WorkspaceStore}=$props();
 let team=$derived(canWrite(store.user?.role??'','customers')&&hasFeature('care')&&!store.access?.suspended);
 let tab=$derived(route.query.get('tab')==='problems'||!team?'problems':route.query.get('tab')==='safety'?'safety':'reports');
 let reporting=$state(false);let problemId=$state('');let more=$state('');
 let problem=$derived(store.problems.find(p=>p.id===problemId));
 let problemsWaiting=$derived(store.problems.filter(p=>p.status!=='resolved').length);
 const problemMenu=(p:Problem)=>[{label:'Open',icon:FolderOpen,run:()=>{problemId=p.id;more=''}}];
 async function sendMore(e:SubmitEvent){e.preventDefault();if(!problem)return;busy=true;try{toast.success((await store.addToProblem(problem.id,more.trim())).message);more=''}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 // Right-click a report (long-press on a phone) to open it or copy how to reach whoever sent it.
 const copyText=(text:string)=>navigator.clipboard.writeText(text).then(()=>toast.success('Copied'),()=>toast.error('Copying is blocked in this browser'));
 const reportMenu=(t:Ticket)=>[{label:'Open',icon:FolderOpen,run:()=>{openId=t.id;reply=''}},!!(t.phone||t.email)&&{label:`Copy ${t.phone?'phone':'email'}`,icon:Copy,run:()=>copyText(t.phone||t.email)}];
 let error=$state('');let loading=$state(true);let busy=$state(false);let openId=$state('');let reply=$state('');let report=$state<SafetyReport|null>(null);
 onMount(()=>{Promise.all([store.loadProblems(),...(team?[store.loadTickets(),store.safetyReport().then(r=>report=r)]:[])]).catch(e=>error=(e as Error).message).finally(()=>loading=false)});
 let ticket=$derived(store.tickets.find(t=>t.id===openId));
 // Reports of fraud and misused data come first, then the oldest waiting.
 let list=$derived([...store.tickets].sort((a,b)=>Number(a.status==='resolved')-Number(b.status==='resolved')||Number(safetyTopic(b.topic))-Number(safetyTopic(a.topic))));
 let waiting=$derived(store.tickets.filter(t=>t.status!=='resolved').length);
 async function send(e:SubmitEvent){e.preventDefault();if(!ticket)return;busy=true;try{toast.success((await store.replyTicket(ticket.id,reply)).message);reply=''}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function mark(t:Ticket,status:Ticket['status']){busy=true;try{toast.success((await store.setTicket(t.id,status)).message)}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function copy(text:string){try{await navigator.clipboard.writeText(text);toast.success('Copied')}catch{toast.error('Copying is blocked in this browser.')}}
 let helpPage=$derived(`${location.origin}/help`);
</script>

{#snippet tile(label:string,value:number,note:string,warn=false)}<div class={['grid gap-0.5 rounded-lg border p-3',warn&&value>0&&'border-black']}><div class="label">{label}</div><div use:fit class="text-2xl font-semibold tabular-nums">{value}</div><div class="label">{note}</div></div>{/snippet}
<div class="grid gap-3">
 <div class="flex flex-wrap items-center justify-between gap-2">{#if team}<p class="label">Customers reach you from the Customer care link on your shared pages, or at <a class="underline underline-offset-2" href={`/help`} target="_blank" rel="noopener">{helpPage}</a> with your company ID, {store.company.slug}.</p>{:else}<p class="label">Something not working in AnnexOne? Report it here; AnnexOne answers under Problems.</p>{/if}
  <div class="flex flex-wrap gap-2">{#if team}<Button variant="outline" size="sm" onclick={()=>copy(helpPage)}><Copy data-icon="inline-start"/>Copy page address</Button>{/if}<Button size="sm" onclick={()=>reporting=true}><MessageSquareWarning data-icon="inline-start"/>Report a problem</Button></div></div>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <Tabs.Root value={tab} onValueChange={v=>go(`/care?tab=${v}`,true)} class="grid gap-3">
  <Tabs.List class="flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Customer care">
   {#each [...(team?[['reports',`Reports${waiting?` (${waiting} open)`:''}`],['safety','Safety report']]:[]),['problems',`Problems${problemsWaiting?` (${problemsWaiting} open)`:''}`]] as [value,label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
  </Tabs.List>
  <Tabs.Content value="reports"><TableMenu rows={list} menu={reportMenu} class="overflow-x-auto rounded-lg border px-2">{#if list.length}<Table.Root class="data-table w-full"><thead><tr><th>Report</th><th>From</th><th>About</th><th>Date</th><th>Status</th></tr></thead><tbody>
   {#each list as t,i (t.id)}<tr data-menu={i}><td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={()=>{openId=t.id;reply=''}}>{t.code}</Button>{#if t.linkName}<div class="label">{t.linkName}</div>{/if}</td><td><div class="font-medium">{t.name}</div><div class="label">{t.phone||t.email}</div></td><td><span class="inline-flex items-center gap-1.5">{#if safetyTopic(t.topic)}<ShieldAlert class="size-4 shrink-0" aria-label="Safety report"/>{/if}{careTopics[t.topic]||t.topic}</span></td><td class="whitespace-nowrap">{dateLabel(t.createdAt)}</td><td><Status value={t.status}/></td></tr>{/each}
  </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">{loading?'Loading…':'No reports yet. What customers send from your links shows here.'}</p>{/if}</TableMenu></Tabs.Content>
  <Tabs.Content value="safety" class="grid gap-3">
   {#if report}
    <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
     {@render tile('Shopping links open',report.shopLinks,'Open to anyone with the address')}
     {@render tile('Customer links open',report.customerLinks,'Each behind an ID and password')}
     {@render tile('Open links with no end',report.noEnd,'Set an end time unless they should stay open',true)}
     {@render tile('Ending within 7 days',report.endingSoon,'Renew any still in use')}
     {@render tile('Reports waiting',report.waiting,'Not yet resolved',true)}
     {@render tile('Safety reports waiting',report.safety,'Fraud or personal data',true)}
     {@render tile('Wrong sign-ins, 30 days',report.refused,'On your customer links',true)}
     {@render tile('Paused or ended links',report.stopped,'Not opening now')}
    </div>
    <div class="overflow-x-auto rounded-lg border px-2">{#if report.recent?.length}<Table.Root class="data-table w-full"><thead><tr><th>When</th><th>What</th><th>Address</th></tr></thead><tbody>{#each report.recent as r}<tr><td class="whitespace-nowrap">{whenLabel(r.at)}</td><td>{r.detail}</td><td class="tabular-nums">{r.ip}</td></tr>{/each}</tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">No wrong sign-ins in the last 30 days.</p>{/if}</div>
   {:else}<p class="label py-8 text-center">{loading?'Loading…':'The safety report is unavailable.'}</p>{/if}
  </Tabs.Content>
  <Tabs.Content value="problems"><TableMenu rows={store.problems} menu={problemMenu} class="overflow-x-auto rounded-lg border px-2">{#if store.problems.length}<Table.Root class="data-table w-full"><thead><tr><th>Report</th><th>About</th><th>By</th><th>Date</th><th>Status</th></tr></thead><tbody>
   {#each store.problems as p,i (p.id)}<tr data-menu={i}><td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={()=>{problemId=p.id;more=''}}>{p.code}</Button>{#if p.page}<div class="label">{p.page}</div>{/if}</td><td>{problemTopics[p.topic]||p.topic}{#if p.messages?.some(m=>m.from==='root')}<div class="label">AnnexOne answered</div>{/if}</td><td>{p.by}</td><td class="whitespace-nowrap">{dateLabel(p.createdAt)}</td><td><Status value={p.status}/></td></tr>{/each}
  </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">{loading?'Loading…':'No problems reported. Use Report a problem when something in AnnexOne does not work.'}</p>{/if}</TableMenu></Tabs.Content>
 </Tabs.Root>
</div>

<ReportProblem {store} bind:open={reporting} sent={()=>go('/care?tab=problems',true)}/>
<Dialog.Root open={!!problem} onOpenChange={o=>{if(!o)problemId=''}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl">{#if problem}{@const p=problem}
 <Dialog.Header><Dialog.Title>{p.code}</Dialog.Title><Dialog.Description>{problemTopics[p.topic]||p.topic} · {p.by} · <Status value={p.status}/></Dialog.Description></Dialog.Header>
 <ul class="grid gap-2">{#each p.messages??[] as m (m.id)}<li class={['grid max-w-[85%] gap-0.5 rounded-lg px-3 py-2',m.from==='root'?'justify-self-start bg-muted':'justify-self-end bg-black text-white']}><p class="whitespace-pre-wrap break-words">{m.text}</p><span class={['text-xs',m.from==='root'?'text-muted-foreground':'text-white/70']}>{m.by} · {whenLabel(m.at)}</span></li>{/each}</ul>
 <form class="grid gap-2" onsubmit={sendMore}><label class="field"><span class="label">{p.status==='resolved'?'Still happening? Writing opens it again':'Anything to add for AnnexOne'}</span><Textarea bind:value={more} rows={3} required minlength={2} maxlength={3000}/></label>
  <div class="flex justify-end"><Button type="submit" disabled={busy||more.trim().length<2}><Send data-icon="inline-start"/>{busy?'Sending…':'Send'}</Button></div></form>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!ticket} onOpenChange={o=>{if(!o)openId=''}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl">{#if ticket}{@const t=ticket}
 <Dialog.Header><Dialog.Title>{t.code}</Dialog.Title><Dialog.Description>{careTopics[t.topic]||t.topic} · {t.name}{t.phone?` · ${t.phone}`:''}{t.email?` · ${t.email}`:''}</Dialog.Description></Dialog.Header>
 <ul class="grid gap-2">{#each t.messages as m (m.id)}<li class={['grid max-w-[85%] gap-0.5 rounded-lg px-3 py-2',m.from==='team'?'justify-self-end bg-black text-white':'justify-self-start bg-muted']}><p class="whitespace-pre-wrap break-words">{m.text}</p><span class={['text-xs',m.from==='team'?'text-white/70':'text-muted-foreground']}>{m.by} · {whenLabel(m.at)}</span></li>{/each}</ul>
 <form class="grid gap-2" onsubmit={send}><label class="field"><span class="label">Your reply{t.email?', also emailed to them':', shown on their report page'}</span><Textarea bind:value={reply} rows={3} required minlength={2} maxlength={2000}/></label>
  <div class="flex flex-wrap justify-between gap-2"><NativeSelect class="w-40" aria-label="Status" value={t.status} disabled={busy} onchange={e=>mark(t,e.currentTarget.value as Ticket['status'])}><option value="open">Open</option><option value="working">In progress</option><option value="resolved">Resolved</option></NativeSelect><Button type="submit" disabled={busy}><Send data-icon="inline-start"/>{busy?'Sending…':'Send reply'}</Button></div></form>
{/if}</Dialog.Content></Dialog.Root>
