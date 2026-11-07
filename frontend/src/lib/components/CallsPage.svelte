<script lang="ts">
 import { onMount } from 'svelte';
 import { BellRing, Copy, Link2, MessageCircle, Phone, PhoneIncoming, PhoneMissed, PhoneOutgoing, Plus, Radio, Video, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import { phone, callAbout } from '$lib/phone.svelte';
 import { patterns, title as titleCase, validPhone } from '$lib/validate';
 import { callSeconds, canWrite, clock, imageSrc, invitePath, whenLabel, type Call } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Calls: the team to call (who has AnnexPrime open now), live show invites to send a customer, and the call log. Customers also
 // call from a shopping link that has Video and voice calls turned on (Links); every call rings whoever is in and may answer.
 let {store}:{store:WorkspaceStore}=$props();
 let me=$derived(store.user!);
 let answers=$derived(canWrite(me.role,'customers'));
 onMount(()=>{const load=()=>store.loadCalls().catch(e=>toast.error((e as Error).message));void load();
  // Who is in changes without anyone saving anything: the list is read again every half minute.
  const t=setInterval(()=>void store.loadCalls().catch(()=>{}),30000);return()=>clearInterval(t)});
 let data=$derived(store.calls);
 let alerts=$state(typeof Notification==='undefined'?'unsupported':Notification.permission);
 async function allowAlerts(){try{alerts=await Notification.requestPermission()}catch{alerts='denied'}}

 // A live show invite: who it is for, call or video, the products to show, and how long the page stays open.
 const blank=()=>({name:'',phone:'',video:true,note:'',hours:24,productIds:[] as string[]});
 let form=$state<ReturnType<typeof blank>|null>(null);let find=$state('');let made=$state<Call|null>(null);let busy=$state(false);
 let customers=$derived(store.view.filter(r=>r.kind==='customers'));
 let products=$derived(store.view.filter(r=>r.kind==='products'));
 let listed=$derived.by(()=>{const q=find.trim().toLowerCase();return products.filter(p=>!q||[p.name,p.code,p.group,p.purity].join(' ').toLowerCase().includes(q)).slice(0,80)});
 // Typing a known customer's name fills their phone.
 function pickCustomer(){if(!form)return;const c=customers.find(x=>x.name.toLowerCase()===form!.name.trim().toLowerCase());if(c&&!form.phone)form.phone=c.phones[0]??''}
 async function invite(e:SubmitEvent){e.preventDefault();if(!form)return;if(form.phone.trim()&&!validPhone(form.phone.trim())){toast.error('Enter a valid phone number, or leave it blank');return}
  busy=true;try{const r=await store.createInvite({...form,name:form.name.trim(),phone:form.phone.trim(),note:form.note.trim()});made=r.data;form=null;toast.success(r.message)}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 const url=(c:Call)=>location.origin+invitePath(c);
 async function copy(c:Call){try{await navigator.clipboard.writeText(url(c));toast.success('Link copied')}catch{toast.error('Copy the link from the box')}}
 // WhatsApp opens with the message written; the person sends it themselves. A 10-digit Indian number gets +91.
 const whatsapp=(c:Call)=>{const d=(c.from.phone??'').replace(/\D/g,''),to=d.length===10?'91'+d:d;return `https://wa.me/${to}?text=${encodeURIComponent(`Hello ${c.from.name}, ${store.company.name} invites you to a live ${c.video?'video':'voice'} call to see our jewellery. Open this link to call us: ${url(c)}`)}`};
 async function closeInvite(c:Call){try{toast.success((await store.endInvite(c.id)).message)}catch(e){toast.error((e as Error).message)}}

 // The log, from this person's side: who the other party was and which way the call went.
 const outgoing=(c:Call)=>c.from.type==='team'&&c.from.id===me.id;
 const other=(c:Call)=>outgoing(c)?c.to:c.from;
 const statusText=(c:Call)=>c.status==='missed'?'Missed':c.status==='declined'?'Declined':c.status==='ringing'?'Ringing':c.status==='active'?'On now':clock(callSeconds(c));
 const dial=(p='')=>`tel:${p.replace(/[^\d+]/g,'')}`;
</script>

<div class="grid gap-6">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <p class="label max-w-2xl">Voice and video calls with your team and your customers. Customers call from a shopping link with <a href="/links" class="underline hover:text-black">Video and voice calls</a> turned on, or from a live show invite; show them products on your camera while you talk.</p>
  <div class="flex flex-wrap gap-2">
   {#if alerts!=='granted'&&alerts!=='unsupported'}<Button variant="outline" onclick={allowAlerts} disabled={alerts==='denied'} title={alerts==='denied'?'Allow notifications for this site in the browser settings':''}><BellRing data-icon="inline-start"/>Alert me of calls</Button>{/if}
   {#if answers}<Button onclick={()=>{form=blank();find=''}}><Plus data-icon="inline-start"/>Live show invite</Button>{/if}
  </div>
 </div>

 <div class="grid gap-6 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.6fr)]">
  <section class="min-w-0 self-start rounded-lg border">
   <div class="border-b px-4 py-3"><h2 class="font-semibold">Your team</h2><p class="label">A dot shows who has AnnexPrime open and can pick up.</p></div>
   <ul>{#each [...data.people].sort((a,b)=>Number(b.online)-Number(a.online)) as p (p.id)}<li class="flex items-center gap-3 border-b px-4 py-2.5 last:border-0">
    <span class="relative grid size-9 shrink-0 place-items-center rounded-full bg-muted text-xs font-semibold">{p.name.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase()}<span class={['absolute -right-0.5 -bottom-0.5 size-3 rounded-full border-2 border-white',p.online?'bg-green-600':'bg-neutral-300']} title={p.online?'In AnnexPrime now':'Not in AnnexPrime'}></span></span>
    <span class="min-w-0 flex-1"><span class="block truncate font-medium">{p.name}</span><span class="label capitalize">{p.role}{p.online?' · in now':''}</span></span>
    <Button variant="ghost" size="icon" aria-label={`Voice call ${p.name}`} title="Voice call" disabled={phone.busy||!!phone.session} onclick={()=>phone.start(p,false)}><Phone/></Button>
    <Button variant="ghost" size="icon" aria-label={`Video call ${p.name}`} title="Video call" disabled={phone.busy||!!phone.session} onclick={()=>phone.start(p,true)}><Video/></Button>
   </li>{:else}<li class="label px-4 py-3">Nobody else is on the team yet. Add people in Team.</li>{/each}</ul>
  </section>

  <div class="grid min-w-0 content-start gap-6">
   {#if answers}<section class="min-w-0 rounded-lg border">
    <div class="border-b px-4 py-3"><h2 class="font-semibold">Live show invites</h2><p class="label">A page for one customer with the products you chose. They tap it to call you; whoever is in answers.</p></div>
    <ul>{#each data.invites as c (c.id)}<li class="flex flex-wrap items-center gap-3 border-b px-4 py-2.5 last:border-0">
     <span class="grid size-9 shrink-0 place-items-center rounded-full bg-muted"><Radio class="size-4"/></span>
     <span class="min-w-0 flex-1"><span class="block truncate font-medium">{c.from.name}{c.from.phone?` · ${c.from.phone}`:''}</span><span class="label block truncate">{c.video?'Video':'Voice'} · {(c.productIds?.length??0)} product{c.productIds?.length===1?'':'s'} · open until {whenLabel(c.expiresAt!)} · by {c.to.name}</span></span>
     <span class="flex gap-1"><Button variant="ghost" size="icon" aria-label="Copy link" title="Copy link" onclick={()=>copy(c)}><Copy/></Button><Button variant="ghost" size="icon" href={whatsapp(c)} target="_blank" rel="noopener noreferrer" aria-label="Send on WhatsApp" title="Send on WhatsApp"><MessageCircle/></Button><Button variant="ghost" size="icon" aria-label="Close invite" title="Close invite" onclick={()=>closeInvite(c)}><X/></Button></span>
    </li>{:else}<li class="label px-4 py-3">No open invites. Make one to show a customer pieces on video.</li>{/each}</ul>
   </section>{/if}

   <section class="min-w-0 rounded-lg border">
    <div class="border-b px-4 py-3"><h2 class="font-semibold">Recent calls</h2><p class="label">Customers' calls and your own team calls, newest first. A missed customer call is also a notification.</p></div>
    <ul>{#each data.calls as c (c.id)}{@const o=other(c)}<li class="flex flex-wrap items-center gap-3 border-b px-4 py-2.5 last:border-0">
     <span class={['grid size-9 shrink-0 place-items-center rounded-full',c.status==='missed'||c.status==='declined'?'bg-destructive/10 text-destructive':'bg-muted']}>{#if c.status==='missed'||c.status==='declined'}<PhoneMissed class="size-4"/>{:else if outgoing(c)}<PhoneOutgoing class="size-4"/>{:else}<PhoneIncoming class="size-4"/>{/if}</span>
     <span class="min-w-0 flex-1"><span class="block truncate font-medium">{o.name}{o.type==='visitor'?' · customer':''}</span>
      <span class="label block truncate">{c.video?'Video':'Voice'} · {whenLabel(c.createdAt)}{c.from.type==='visitor'&&c.answeredAt?` · answered by ${c.to.name}`:''}{callAbout(c)?` · ${callAbout(c)}`:''}</span></span>
     <span class={['text-sm tabular-nums',c.status==='missed'&&'text-destructive font-medium']}>{statusText(c)}</span>
     {#if o.type==='visitor'&&o.phone}<span class="flex gap-1"><Button variant="ghost" size="icon" href={dial(o.phone)} aria-label={`Phone ${o.name}`} title="Call back on the phone"><Phone/></Button></span>
     {:else if o.type==='team'&&o.id}<span class="flex gap-1"><Button variant="ghost" size="icon" aria-label={`Voice call ${o.name}`} title="Voice call" disabled={phone.busy||!!phone.session} onclick={()=>phone.start({id:o.id!,name:o.name},false)}><Phone/></Button><Button variant="ghost" size="icon" aria-label={`Video call ${o.name}`} title="Video call" disabled={phone.busy||!!phone.session} onclick={()=>phone.start({id:o.id!,name:o.name},true)}><Video/></Button></span>{/if}
    </li>{:else}<li class="label px-4 py-3">No calls yet.</li>{/each}</ul>
   </section>
  </div>
 </div>
</div>

<Dialog.Root open={!!form} onOpenChange={o=>{if(!o)form=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl">{#if form}
 <Dialog.Header><Dialog.Title>Live show invite</Dialog.Title><Dialog.Description>A page for one customer: the pieces you choose, and a button to call you. Send its link on WhatsApp.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={invite}>
  <div class="grid gap-3 sm:grid-cols-2">
   <label class="field"><span class="label">Customer's name</span><Input bind:value={form.name} required minlength={2} maxlength={100} list="invite-customers" oninput={titleCase} onchange={pickCustomer}/></label>
   <datalist id="invite-customers">{#each customers.slice(0,500) as c (c.id)}<option value={c.name}></option>{/each}</datalist>
   <label class="field"><span class="label">Phone (for WhatsApp)</span><Input bind:value={form.phone} type="tel" pattern={patterns.phone}/></label>
  </div>
  <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Kind of call">{#each [[true,'Video call'],[false,'Voice call']] as [v,label] (label)}<label class="choice"><input type="radio" class="sr-only" name="kind" checked={form.video===v} onchange={()=>form!.video=v as boolean}/>{label}</label>{/each}</div>
  <div class="grid gap-2"><span class="label">Products to show ({form.productIds.length} chosen)</span><Input aria-label="Search products" placeholder="Search products…" bind:value={find}/>
   <ul class="grid max-h-56 gap-0.5 overflow-y-auto rounded-md border p-1">{#each listed as p (p.id)}<li><label class="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 hover:bg-muted"><input type="checkbox" checked={form.productIds.includes(p.id)} disabled={!form.productIds.includes(p.id)&&form.productIds.length>=30} onchange={e=>{form!.productIds=e.currentTarget.checked?[...form!.productIds,p.id]:form!.productIds.filter(x=>x!==p.id)}}/>{#if p.images[0]}<img src={imageSrc(p.images[0])} alt="" loading="lazy" class="size-8 rounded object-cover"/>{/if}<span class="min-w-0 flex-1 truncate">{p.name}</span><span class="label">{p.code}</span></label></li>{:else}<li class="label p-2">No product matches.</li>{/each}</ul>
  </div>
  <label class="field"><span class="label">Note for the customer (optional)</span><Textarea bind:value={form.note} rows={2} maxlength={500} placeholder="The bridal sets we spoke about"/></label>
  <label class="field"><span class="label">The page stays open for</span><select class="select" bind:value={form.hours}>{#each [[2,'2 hours'],[6,'6 hours'],[24,'1 day'],[72,'3 days'],[168,'7 days']] as [h,label] (h)}<option value={h}>{label}</option>{/each}</select></label>
  <Button type="submit" disabled={busy}>{busy?'Making…':'Make invite'}</Button>
 </form>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!made} onOpenChange={o=>{if(!o)made=null}}><Dialog.Content class="sm:max-w-lg">{#if made}
 <Dialog.Header><Dialog.Title>Invite ready for {made.from.name}</Dialog.Title><Dialog.Description>Anyone with this link can call you until {whenLabel(made.expiresAt!)}. Keep AnnexPrime open to pick up.</Dialog.Description></Dialog.Header>
 <div class="flex items-center gap-2 rounded-md border bg-muted px-3 py-2"><Link2 class="size-4 shrink-0"/><input class="min-w-0 flex-1 bg-transparent text-sm outline-none" readonly value={url(made)} aria-label="Invite link" onfocus={e=>e.currentTarget.select()}/></div>
 <div class="flex flex-wrap gap-2"><Button onclick={()=>copy(made!)}><Copy data-icon="inline-start"/>Copy link</Button><Button variant="outline" href={whatsapp(made)} target="_blank" rel="noopener noreferrer"><MessageCircle data-icon="inline-start"/>Send on WhatsApp</Button></div>
{/if}</Dialog.Content></Dialog.Root>
