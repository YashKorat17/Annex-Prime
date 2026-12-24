<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { BadgeCheck, Ban, ChevronDown, ChevronRight, Gift, Search, UserCheck, XCircle } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import { endSubscription, giveSubscription, rootAccounts, rootOverview, rootPlans, setAiAccess, setLiveRateAccess, setStorageLimit, suspendAccount, releaseGstin, setVerified, type GiveInput } from '$lib/root';
 import { accessLabel, dateLabel, money, type Plan, type RootAccount, type RootOverview } from '$lib/types';
 import RootFiles from './RootFiles.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Users and accounts: every account on the server (its owner, companies and team) with its plan. Give a plan or full access, free of
 // charge or paid, for a time or for good; end it; suspend an account or let it work again. Everyone: every person, flat.
 let {store,locked}:{store:WorkspaceStore;locked:(e:unknown)=>boolean}=$props();
 const size=50;
 let overview=$state<RootOverview|null>(null);let rows=$state<RootAccount[]>([]);let total=$state(0);let plans=$state<Plan[]>([]);
 let q=$state('');let filter=$state('');let view=$state<'accounts'|'people'>('accounts');let page=$state(0);
 let loading=$state(true);let busy=$state(false);let expanded=$state<string[]>([]);
 async function load(){loading=true;try{const [o,r,p]=await Promise.all([rootOverview(),rootAccounts(q.trim(),filter,size,page*size),rootPlans()]);overview=o;rows=r.data;total=r.total??r.data.length;plans=p.plans}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{loading=false}}
 // Loads when the tab opens, and again when another tab or device changes something here (live updates, area root).
 $effect(()=>{void store.changes.root;untrack(()=>void load())});
 let timer:ReturnType<typeof setTimeout>|undefined;
 function search(){clearTimeout(timer);timer=setTimeout(()=>{page=0;void load()},300)}
 // Everyone: each account's owner, then its team, with the account's plan.
 let people=$derived((rows??[]).flatMap(x=>x?[{id:x.id,name:x.name,email:x.email,username:x.username,role:x.root?'root':'owner',root:!!x.root,aiFull:!!x.aiFull,liveRate:!!x.liveRate,active:x.active,company:(x.companies??[]).map(c=>c.name).join(', '),account:x},...(x.team??[]).map(m=>({id:m.id,name:m.name,email:m.email,username:m.username,role:m.role,root:false,aiFull:!!m.aiFull,liveRate:!!m.liveRate,active:m.active,company:m.company,account:x}))]:[]));
 const toggle=(id:string)=>expanded=expanded.includes(id)?expanded.filter(x=>x!==id):[...expanded,id];
 async function run(call:()=>Promise<{message:string}>){busy=true;try{toast.success((await call()).message);await load();return true}catch(e){if(!locked(e))toast.error((e as Error).message);return false}finally{busy=false}}
 // Days are India's: a subscription runs to the end of its last day there.
 const ist=(ms:number)=>new Date(ms+19800000).toISOString().slice(0,10);
 const today=()=>ist(Date.now());
 const lastDayFor=(days:number)=>{const [y,m,d]=today().split('-').map(Number);return new Date(Date.UTC(y,m-1,d+days-1)).toISOString().slice(0,10)};
 const lastDayOf=(endsAt:string)=>ist(new Date(endsAt).getTime()-1000);
 let giving=$state<RootAccount|null>(null);let give=$state<GiveInput>({planId:'',full:false,free:false,endsAt:'',note:''});
 function openGive(x:RootAccount){const s=x.subscription;const first=plans.find(p=>p.active);giving=x;give={planId:s?.planId||first?.id||'',full:s?!!s.full:!first,free:!!s?.free,endsAt:s?.endsAt?lastDayOf(s.endsAt):first?.days?lastDayFor(first.days):'',note:s?.note??''}}
 function pick(id:string){give.full=id==='full';give.planId=give.full?'':id;const p=plans.find(x=>x.id===id);give.endsAt=p?.days?lastDayFor(p.days):''}
 async function saveGive(e:SubmitEvent){e.preventDefault();const x=giving;if(!x)return;if(await run(()=>giveSubscription(x.id,{...give,note:give.note.trim()})))giving=null}
 let ending=$state<RootAccount|null>(null);
 let suspending=$state<RootAccount|null>(null);let reason=$state('');
 async function saveSuspend(e:SubmitEvent){e.preventDefault();const x=suspending;if(!x)return;if(await run(()=>suspendAccount(x.id,true,reason.trim())))suspending=null}
 // The files one of the account's companies keeps, to look through and delete (RootFiles).
 let filesOf=$state<{id:string;name:string}|null>(null);
 let storageTarget=$state<RootAccount|null>(null);let storageMb=$state(0);
 function openStorage(x:RootAccount){storageTarget=x;storageMb=x.storageMb??0}
 async function saveStorage(e:SubmitEvent){e.preventDefault();const x=storageTarget;if(!x)return;if(await run(()=>setStorageLimit(x.id,Number(storageMb)||0)))storageTarget=null}
 const sourceNote=(x:RootAccount)=>x.root?'The root account':x.access.source==='subscription'?(x.subscription?.full?'Full access':'Subscription'):x.access.source==='default'?'Default plan':'No default plan: every feature';
</script>

{#snippet tile(label:string,value:string|number,note='')}<div class="grid gap-0.5 rounded-lg border p-3"><div class="label">{label}</div><div use:fit class="truncate text-2xl font-semibold tabular-nums">{value}</div>{#if note}<div class="label">{note}</div>{/if}</div>{/snippet}
{#snippet plan(x:RootAccount)}<div class="grid gap-1"><span class="font-medium">{x.access.plan}</span><span class="flex flex-wrap gap-1">{#if x.access.free}<Badge variant="outline">Free</Badge>{/if}{#if x.access.endsAt}<Badge variant="outline">Until {dateLabel(lastDayOf(x.access.endsAt))}</Badge>{/if}{#if x.access.ended}<Badge variant="outline">Ended {dateLabel(lastDayOf(x.access.ended))}</Badge>{/if}{#if x.access.suspended}<Badge>Suspended</Badge>{/if}</span><span class="label">{sourceNote(x)}</span></div>{/snippet}

<div class="grid gap-4">
 {#if overview}<div class="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-5">
  {@render tile('Accounts',overview.accounts,`${overview.companies} companies`)}
  {@render tile('People',overview.users,`${overview.activeUsers} can sign in`)}
  {@render tile('Live subscriptions',overview.subscriptions,`${overview.free} free of charge`)}
  {@render tile('Ended subscriptions',overview.ended,'Now on the default plan')}
  {@render tile('Default plan',overview.defaultPlan||'None',overview.defaultPlan?'Accounts without a subscription':'Accounts without one keep every feature')}
  {@render tile('Suspended',overview.suspended,'Accounts stopped')}
  {@render tile('Problems waiting',overview.problems,'Not yet resolved')}
  {@render tile('Blocks running',overview.blocks,'Browsers and clients kept out')}
  {@render tile('Plans',overview.plans)}
 </div>{/if}
 <div class="flex flex-wrap items-center gap-2">
  <label class="relative min-w-60 flex-1"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><span class="sr-only">Search accounts</span><Input class="pl-8" bind:value={q} oninput={search} placeholder="Name, email, username, company, company ID or GSTIN"/></label>
  <NativeSelect class="w-48" aria-label="Show" bind:value={filter} onchange={()=>{page=0;void load()}}><option value="">Every account</option><option value="subscribed">Live subscription</option><option value="free">Free of charge</option><option value="ended">Subscription ended</option><option value="none">Never subscribed</option><option value="default">On the default plan</option><option value="suspended">Suspended</option></NativeSelect>
  <ToggleGroup.Root type="single" variant="outline" size="sm" value={view} onValueChange={v=>{if(v)view=v as typeof view}} aria-label="View">{#each [['accounts','Accounts'],['people','Everyone']] as [v,l] (v)}<ToggleGroup.Item value={v}>{l}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
 </div>
 <div class="overflow-x-auto rounded-lg border px-2">
  {#if !rows.length}<p class="label px-2 py-8 text-center">{loading?'Loading…':'No account matches.'}</p>
  {:else if view==='accounts'}<Table.Root class="data-table w-full"><thead><tr><th></th><th>Account</th><th>Companies</th><th>Team</th><th>Plan</th><th>Joined</th><th class="text-right">Manage</th></tr></thead><tbody>
   {#each rows as x (x.id)}
    <tr>
     <td><Button variant="ghost" size="icon-xs" aria-label={expanded.includes(x.id)?'Hide companies and team':'Show companies and team'} aria-expanded={expanded.includes(x.id)} onclick={()=>toggle(x.id)}>{#if expanded.includes(x.id)}<ChevronDown class="size-4"/>{:else}<ChevronRight class="size-4"/>{/if}</Button></td>
     <td><div class="font-medium">{x.name}{#if x.root}<Badge class="ml-1.5">Root</Badge>{/if}{#if !x.active}<Badge variant="outline" class="ml-1.5">Off</Badge>{/if}{#if x.deleteAt}<Badge variant="outline" class="ml-1.5">Deleting {dateLabel(x.deleteAt)}</Badge>{/if}</div><div class="label">{x.email}{x.username?` · @${x.username}`:''}</div></td>
     <td>{#each x.companies??[] as co (co.id)}<div>{co.name}<span class="label"> · {co.slug}</span></div>{/each}</td>
     <td class="tabular-nums">{(x.team??[]).length}</td>
     <td>{@render plan(x)}</td>
     <td class="whitespace-nowrap">{dateLabel(x.createdAt)}</td>
     <td><div class="flex justify-end gap-1">{#if !x.root}
      <Button size="sm" variant="outline" disabled={busy} onclick={()=>openGive(x)}><Gift data-icon="inline-start"/>Plan</Button>
      <Button size="sm" variant="outline" disabled={busy} onclick={()=>openStorage(x)}>Storage</Button>
      {#if x.subscription}<Button size="icon-sm" variant="ghost" disabled={busy} title="End the subscription now" aria-label={`End ${x.name}'s subscription`} onclick={()=>ending=x}><XCircle/></Button>{/if}
      {#if x.access.suspended}<Button size="sm" variant="outline" disabled={busy} onclick={()=>run(()=>suspendAccount(x.id,false))}><UserCheck data-icon="inline-start"/>Resume</Button>
      {:else}<Button size="icon-sm" variant="ghost" disabled={busy} title="Suspend the account" aria-label={`Suspend ${x.name}'s account`} onclick={()=>{suspending=x;reason=''}}><Ban/></Button>{/if}
     {/if}</div></td>
    </tr>
    {#if expanded.includes(x.id)}<tr><td></td><td colspan="6"><div class="grid gap-3 py-2 md:grid-cols-2">
     <div><h4 class="label mb-1 font-medium uppercase">Companies</h4>{#each x.companies??[] as co (co.id)}<div class="border-b py-1 last:border-0"><span class="font-medium">{co.name}</span>{#if co.verified}<BadgeCheck class="ml-1 inline size-4 fill-sky-600 text-white" aria-label="Verified"/>{/if}{#if co.main}<span class="label"> · registered</span>{/if}{#if !x.root}<Button size="sm" variant="ghost" class="ml-1 h-6 px-2 text-xs" disabled={busy} onclick={()=>run(async()=>{const r=await setVerified(co.id,!co.verified);co.verified=r.data.verified;return r})}>{co.verified?'Take off the badge':'Give the verified badge'}</Button>{:else}<span class="label"> · verified as root's</span>{/if}<Button size="sm" variant="ghost" class="ml-1 h-6 px-2 text-xs" onclick={()=>filesOf=co}>Files</Button>{#if co.gstin}<Button size="sm" variant="ghost" class="ml-1 h-6 px-2 text-xs" disabled={busy} onclick={()=>{if(confirm(`Take GSTIN ${co.gstin} off ${co.name}? Do this when its real holder has shown you that it is theirs.`))void run(async()=>{const r=await releaseGstin(co.id);co.gstin='';return r})}}>Take off the GSTIN</Button>{/if}<div class="label">{co.slug}{co.gstin?` · ${co.gstin}`:''}{co.city?` · ${co.city}, ${co.state}`:''} · since {dateLabel(co.createdAt)}</div></div>{/each}</div>
     <div><h4 class="label mb-1 font-medium uppercase">Team</h4>{#each x.team??[] as m (m.id)}<div class="border-b py-1 last:border-0"><span class="font-medium">{m.name}</span><span class="label capitalize"> · {m.role}{m.active?'':' · off'}</span><div class="label">{m.email} · {m.company}</div></div>{:else}<p class="label">The owner alone.</p>{/each}</div>
     {#if x.subscription}<p class="label md:col-span-2">Subscription since {dateLabel(x.subscription.startsAt)}, given by {x.subscription.by}{x.subscription.note?`: ${x.subscription.note}`:''}</p>{/if}
     {#if x.access.suspended}<p class="md:col-span-2">Suspended: {x.access.suspended}</p>{/if}
    </div></td></tr>{/if}
   {/each}
  </tbody></Table.Root>
  {:else}<Table.Root class="data-table w-full"><thead><tr><th>Person</th><th>Role</th><th>Company</th><th>Account's plan</th><th title="Every model of AI insights: forecasts, patterns, reordering, the analytics engine. Without it the person sees Statistics, Demand and Customers.">AI insights</th><th title="Live rates (MCX Futures, Alt+R, and Live Bullion Rates). Root user always has access.">Live rate</th></tr></thead><tbody>
   {#each people as p (p.id)}<tr><td><div class="font-medium">{p.name}{#if !p.active}<Badge variant="outline" class="ml-1.5">Off</Badge>{/if}</div><div class="label">{p.email}{p.username?` · @${p.username}`:''}</div></td><td class="capitalize">{p.role}</td><td>{p.company}</td><td>{accessLabel(p.account.access)}{p.account.access.suspended?' · suspended':''}</td><td>{#if p.root}<span class="label">Always</span>{:else}<label class="flex items-center gap-2"><Checkbox checked={p.aiFull} disabled={busy} aria-label={`Every model of AI insights for ${p.name}`} onCheckedChange={v=>run(()=>setAiAccess(p.id,!!v))}/><span class="label">{p.aiFull?'Every model':'Statistics'}</span></label>{/if}</td><td>{#if p.root}<span class="label">Always</span>{:else}<label class="flex items-center gap-2"><Checkbox checked={p.liveRate} disabled={busy} aria-label={`Live rate access for ${p.name}`} onCheckedChange={v=>run(()=>setLiveRateAccess(p.id,!!v))}/><span class="label">{p.liveRate?'Allowed':'Off'}</span></label>{/if}</td></tr>{/each}
  </tbody></Table.Root>{/if}
 </div>
 {#if total>size}<div class="flex items-center justify-between gap-2"><span class="label">{page*size+1}–{Math.min(total,(page+1)*size)} of {total} accounts</span><div class="flex gap-2"><Button size="sm" variant="outline" disabled={loading||page===0} onclick={()=>{page--;void load()}}>Previous</Button><Button size="sm" variant="outline" disabled={loading||(page+1)*size>=total} onclick={()=>{page++;void load()}}>Next</Button></div></div>{/if}
</div>

<Dialog.Root open={!!giving} onOpenChange={o=>{if(!o)giving=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">{#if giving}
 <Dialog.Header><Dialog.Title>Plan for {giving.name}</Dialog.Title><Dialog.Description>Every company of the account and its whole team get it at once. Now: {accessLabel(giving.access)}.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={saveGive}>
  <label class="field"><span class="label">Plan</span><NativeSelect class="w-full" value={give.full?'full':give.planId} onchange={e=>pick(e.currentTarget.value)} required>
   {#each plans.filter(p=>p.active) as p (p.id)}<option value={p.id}>{p.name} · {p.pricePaise?money(p.pricePaise):'₹0'}{p.days?` for ${p.days} days`:''}</option>{/each}
   <option value="full">Full access: every feature, no limits</option>
  </NativeSelect></label>
  {#if !plans.some(p=>p.active)}<p class="label">No plan is on yet; make one under Plans, or give full access.</p>{/if}
  <label class="flex items-center gap-2"><Checkbox bind:checked={give.free}/><span>Free of charge</span></label>
  <label class="field"><span class="label">Last day (blank: no end)</span><div class="flex gap-2"><Input type="date" bind:value={give.endsAt} min={today()}/><Button type="button" variant="outline" onclick={()=>give.endsAt=''}>No end</Button></div></label>
  <label class="field"><span class="label">Note (optional, for you)</span><Input bind:value={give.note} maxlength={300} placeholder="Paid by UPI on 16 Nov, trial, partner…"/></label>
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>giving=null}>Cancel</Button><Button type="submit" disabled={busy||(!give.full&&!give.planId)}>{busy?'Saving…':'Give plan'}</Button></div>
 </form>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!ending} onOpenChange={o=>{if(!o)ending=null}}><Dialog.Content class="sm:max-w-md">{#if ending}{@const x=ending}
 <Dialog.Header><Dialog.Title>End {x.name}'s subscription?</Dialog.Title><Dialog.Description>It ends now. The account goes to {overview?.defaultPlan?`the default plan, ${overview.defaultPlan}`:'every feature, as no plan is the default'}.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>ending=null}>Keep it</Button><Button variant="destructive" disabled={busy} onclick={async()=>{if(await run(()=>endSubscription(x.id)))ending=null}}>End subscription</Button></div>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!suspending} onOpenChange={o=>{if(!o)suspending=null}}><Dialog.Content class="sm:max-w-md">{#if suspending}
 <Dialog.Header><Dialog.Title>Suspend {suspending.name}'s account?</Dialog.Title><Dialog.Description>Every person of the account is signed out. They can sign in only to read why and report a problem, until you resume it. Their data stays.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={saveSuspend}>
  <label class="field"><span class="label">Why (they read this)</span><Textarea bind:value={reason} rows={3} required minlength={3} maxlength={200} placeholder="Payment due since 1 Nov"/></label>
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>suspending=null}>Cancel</Button><Button type="submit" variant="destructive" disabled={busy||reason.trim().length<3}>Suspend account</Button></div>
 </form>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!filesOf} onOpenChange={o=>{if(!o)filesOf=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">{#if filesOf}
 <Dialog.Header><Dialog.Title>Files of <span translate="no">{filesOf.name}</span></Dialog.Title><Dialog.Description>What it keeps in Storage and the CAD Designer. You see names and sizes; what you delete is gone for good.</Dialog.Description></Dialog.Header>
 <RootFiles company={filesOf} failed={e=>{if(locked(e))filesOf=null;else toast.error((e as Error).message)}}/>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!storageTarget} onOpenChange={o=>{if(!o)storageTarget=null}}><Dialog.Content class="sm:max-w-sm">{#if storageTarget}
 <Dialog.Header><Dialog.Title>Storage limit for {storageTarget.name}</Dialog.Title><Dialog.Description>Set custom storage limit in MB. Use 0 for plan/default (200 MB), or -1 for unlimited.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={saveStorage}>
  <label class="field"><span class="label">Storage limit (MB)</span><Input type="number" min={-1} max={1048576} bind:value={storageMb} required/></label>
  <div class="flex flex-wrap gap-1.5">
   <Button type="button" size="sm" variant="outline" onclick={()=>storageMb=0}>Plan default</Button>
   <Button type="button" size="sm" variant="outline" onclick={()=>storageMb=1024}>1 GB</Button>
   <Button type="button" size="sm" variant="outline" onclick={()=>storageMb=5120}>5 GB</Button>
   <Button type="button" size="sm" variant="outline" onclick={()=>storageMb=-1}>Unlimited</Button>
  </div>
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>storageTarget=null}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':'Save limit'}</Button></div>
 </form>
{/if}</Dialog.Content></Dialog.Root>
