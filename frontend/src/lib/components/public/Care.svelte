<script lang="ts">
 import { onMount } from 'svelte';
 import * as Tabs from '$lib/components/ui/tabs';
 import { CircleAlert, CircleCheck, LifeBuoy, Send, ShieldCheck } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import { pub } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { careTopics, statusLabels, whenLabel, type PublicTicket } from '$lib/types';
 import { patterns, title, validEmail, validPhone } from '$lib/validate';
 import Closed from './Closed.svelte';
 // Customer care, open to anyone: report a problem to a business and follow it at a private address, check that a link you were sent is
 // genuine, and read how to stay safe. A link's footer opens this page with ?link=<token>, which says which business it is.
 let {code}:{code?:string}=$props();
 type Check={state:string;type?:string;host?:string;expiresAt?:string;seller?:{name:string;city:string;state:string;gstin:string}};
 const linkToken=(()=>route.query.get('link')||'')();
 const sections=[['report','Report a problem',LifeBuoy],['check','Check a link',ShieldCheck],['safe','Stay safe',CircleCheck]] as const;
 let tab=$state('report');let seller=$state('');
 let form=$state({company:'',topic:'bill',name:'',phone:'',email:'',text:''});let busy=$state(false);let error=$state('');
 let pasted=$state('');let verdict=$state<Check|null>(null);
 let ticket=$state<PublicTicket|null>(null);let closed=$state('');let reply=$state('');
 onMount(()=>{
  if(code){pub<PublicTicket>(`/care/${code}`).then(r=>ticket=r.data).catch(e=>closed=(e as Error).message);return}
  if(linkToken)pub<Check>('/care/check','POST',{link:`/s/${linkToken}`}).then(r=>seller=r.data.seller?.name||'').catch(()=>{/* they can type the company ID */});
 });
 async function report(e:SubmitEvent){e.preventDefault();error='';
  if(!form.phone.trim()&&!form.email.trim()){error='Enter a phone number or an email, so the business can reach you.';return}
  if(form.phone.trim()&&!validPhone(form.phone.trim())){error='Enter a valid phone number.';return}
  if(form.email.trim()&&!validEmail(form.email.trim())){error='Enter a valid email with a supported domain (Gmail, Yahoo, Microsoft, anxme.in).';return}
  busy=true;try{const r=await pub<{track:string}>('/care','POST',{...form,link:linkToken});go(`/help/${r.data.track}`)}catch(err){error=(err as Error).message}finally{busy=false}}
 async function check(e:SubmitEvent){e.preventDefault();busy=true;error='';verdict=null;try{verdict=(await pub<Check>('/care/check','POST',{link:pasted})).data}catch(err){error=(err as Error).message}finally{busy=false}}
 async function answer(e:SubmitEvent){e.preventDefault();busy=true;error='';try{ticket=(await pub<PublicTicket>(`/care/${code}`,'POST',{text:reply})).data;reply=''}catch(err){error=(err as Error).message}finally{busy=false}}
 const words:Record<string,{good:boolean;head:string;body:string}>={
  active:{good:true,head:'This is a genuine link',body:'It belongs to the business below and is open now. Check the name matches who you expected.'},
  paused:{good:true,head:'Genuine, but paused',body:'The business below has paused this link. Ask them if you need it.'},
  expired:{good:true,head:'Genuine, but it has ended',body:'The business below set this link to end. Ask them for a new one.'},
  'other-site':{good:false,head:'This is not our address',body:'Do not type a password or pay on that site. Report it under Report a problem so the business can warn others.'},
  unknown:{good:false,head:'We do not know this link',body:'It was not made here, or it has been deleted. Do not type a password on it.'},
 };
 const tips=[
  ['Never share your password or a code','No business and no one from AnnexOne will ask for your password, a sign-in code or a bank PIN by call or message.'],
  ['Check the address first',`Before typing a password, check the address bar shows ${location.host}. If in doubt, paste the link under Check a link.`],
  ['Your ID is yours alone','A customer ID and password show your invoices and balance. Do not share them, and ask the business for a new password if someone else may know it.'],
  ['Confirm before you pay','An order here takes no payment. Pay only after the business confirms the amount, by a method you have used with them before.'],
  ['Compare the bill','Your account page shows the same invoices the business holds. If a bill or balance looks wrong, report it here and keep the report\'s address.'],
  ['Ask about your data','You can ask a business what it holds about you, or to correct it, with the topic My personal data.'],
 ];
</script>

<svelte:head><title>{ticket?`Report ${ticket.code}`:seller?`Customer care · ${seller}`:'Customer care'} · AnnexOne</title></svelte:head>
{#if closed}<Closed message={closed}/>
{:else}
<div class="min-h-dvh bg-muted/40 p-4 md:p-8">
 <div class="mx-auto grid max-w-2xl gap-4">
  <header class="flex items-center gap-2.5"><img src="/brand.svg" alt="" class="size-7"/><div><h1 class="text-lg font-semibold">Customer care</h1><p class="label">Report a problem, check a link, stay safe</p></div></header>
  {#if code}
   {#if ticket}
    <section class="grid gap-3 rounded-lg border bg-white p-4 md:p-6">
     <div class="flex items-start justify-between gap-3"><div class="min-w-0"><h2 class="font-semibold">{ticket.code}</h2><p class="label">{careTopics[ticket.topic]||ticket.topic}{ticket.seller?` · ${ticket.seller}`:''}</p></div><span class="rounded-full border px-2.5 py-0.5 text-xs font-medium">{statusLabels[ticket.status]||ticket.status}</span></div>
     <p class="rounded-md bg-muted px-3 py-2 text-xs">Keep this page's address to come back. It is private to you; anyone holding it can read this report.</p>
     <ul class="grid gap-2">{#each ticket.messages as m (m.id)}<li class={['grid max-w-[85%] gap-0.5 rounded-lg px-3 py-2',m.from==='team'?'justify-self-start bg-muted':'justify-self-end bg-black text-white']}><p class="whitespace-pre-wrap break-words">{m.text}</p><span class={['text-xs',m.from==='team'?'text-muted-foreground':'text-white/70']}>{m.by} · {whenLabel(m.at)}</span></li>{/each}</ul>
     <form class="grid gap-2" onsubmit={answer}><label class="field"><span class="label">Add a message</span><Textarea bind:value={reply} rows={3} required minlength={2} maxlength={2000}/></label>{#if error}<p class="text-destructive" role="alert">{error}</p>{/if}<Button type="submit" class="justify-self-end" disabled={busy}><Send data-icon="inline-start"/>{busy?'Sending…':'Send'}</Button></form>
    </section>
   {:else}<p class="label py-8 text-center">Loading…</p>{/if}
   <a href="/help" class="label justify-self-start hover:text-black">Back to customer care</a>
  {:else}
   <Tabs.Root bind:value={tab} class="grid gap-3">
    <Tabs.List class="no-scrollbar flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Customer care">
     {#each sections as [value,label,Icon] (value)}<Tabs.Trigger {value} class="-mb-px flex shrink-0 items-center gap-1.5 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black"><Icon class="size-4"/>{label}</Tabs.Trigger>{/each}
    </Tabs.List>
    <Tabs.Content value="report"><form class="grid gap-3 rounded-lg border bg-white p-4 md:p-6" onsubmit={report}>
     {#if seller}<p>This goes to <span class="font-medium">{seller}</span>.</p>
     {:else if !linkToken}<label class="field"><span class="label">Business's company ID (ask them, or open this page from their link)</span><Input bind:value={form.company} required maxlength={50} autocapitalize="none"/></label>{/if}
     <label class="field"><span class="label">What is this about?</span><NativeSelect class="w-full" bind:value={form.topic}>{#each Object.entries(careTopics) as [value,label] (value)}<option {value}>{label}</option>{/each}</NativeSelect></label>
     <div class="grid-form">
      <label class="field sm:col-span-2"><span class="label">Your name</span><Input bind:value={form.name} required minlength={2} maxlength={100} oninput={title} autocomplete="name"/></label>
      <label class="field"><span class="label">Phone</span><Input bind:value={form.phone} type="tel" pattern={patterns.phone} autocomplete="tel"/></label>
      <label class="field"><span class="label">Email</span><Input bind:value={form.email} type="email" maxlength={254} autocomplete="email"/></label>
     </div>
     <label class="field"><span class="label">What happened?</span><Textarea bind:value={form.text} rows={5} required minlength={10} maxlength={2000}/></label>
     <p class="label">Do not type passwords or card numbers here.{form.topic==='fraud'||form.topic==='privacy'?' Reports like this also reach the AnnexOne team, not only the business.':''}</p>
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <Button type="submit" disabled={busy}><Send data-icon="inline-start"/>{busy?'Sending…':'Send report'}</Button>
    </form></Tabs.Content>
    <Tabs.Content value="check"><div class="grid gap-3 rounded-lg border bg-white p-4 md:p-6">
     <p>Paste a link you were sent to see whose it is, before you type a password or pay.</p>
     <form class="flex gap-2" onsubmit={check}><Input aria-label="Link" bind:value={pasted} required maxlength={500} placeholder={`${location.origin}/…`}/><Button type="submit" disabled={busy}>{busy?'Checking…':'Check'}</Button></form>
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     {#if verdict}{@const say=words[verdict.state]??words.unknown}<div class={['grid gap-1 rounded-md border px-3 py-2',!say.good&&'border-destructive']} role="status">
      <p class="flex items-center gap-2 font-semibold">{#if say.good}<CircleCheck class="size-4"/>{:else}<CircleAlert class="text-destructive size-4"/>{/if}{say.head}</p><p>{say.body}</p>
      {#if verdict.host}<p class="label">Address checked: {verdict.host}</p>{/if}
      {#if verdict.seller}<dl class="facts mt-1"><div><dt>Business</dt><dd>{verdict.seller.name}</dd></div><div><dt>Place</dt><dd>{[verdict.seller.city,verdict.seller.state].filter(Boolean).join(', ')||'—'}</dd></div>{#if verdict.seller.gstin}<div><dt>GSTIN</dt><dd>{verdict.seller.gstin}</dd></div>{/if}{#if verdict.expiresAt}<div><dt>Ends</dt><dd>{whenLabel(verdict.expiresAt)}</dd></div>{/if}</dl>{/if}
     </div>{/if}
    </div></Tabs.Content>
    <Tabs.Content value="safe"><ul class="grid gap-2">{#each tips as [head,body] (head)}<li class="grid gap-0.5 rounded-lg border bg-white p-3"><span class="font-medium">{head}</span><span class="text-muted-foreground">{body}</span></li>{/each}</ul></Tabs.Content>
   </Tabs.Root>
  {/if}
 </div>
</div>
{/if}
