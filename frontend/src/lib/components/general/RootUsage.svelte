<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { Download, Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { rootActivity, rootLogs, rootUsage, type LogFile, type Usage, type UsageUser } from '$lib/root';
 import type { Audit } from '$lib/types';
 import { bytes, dateLabel, whenLabel } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Usage (root.rs): every person's use of AnnexOne in the last days (sign-ins, activity-log entries, days used, devices signed in
 // now, last address), each company's records, uploads on disk and activity, and the activity logs the server keeps on disk, a file
 // a day, which deleting a company or restoring a backup never touches. Each download is in your own activity log.
 let {store,locked}:{store:WorkspaceStore;locked:(e:unknown)=>boolean}=$props();
 let days=$state(30);let q=$state('');let view=$state<'people'|'companies'|'activity'|'logs'>('people');
 let usage=$state<Usage|null>(null);let logs=$state<{files:LogFile[];size:number}|null>(null);let loading=$state(true);
 async function load(){loading=true;try{[usage,logs]=await Promise.all([rootUsage(days),rootLogs()])}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{loading=false}}
 $effect(()=>{void store.changes.root;untrack(()=>void load())});
 const has=(...parts:(string|undefined)[])=>!q.trim()||parts.join(' ').toLowerCase().includes(q.trim().toLowerCase());
 let people=$derived((usage?.users??[]).filter(u=>has(u.name,u.email,u.username,u.company,u.lastIp)));
 let companies=$derived((usage?.companies??[]).filter(c=>has(c.name,c.owner,c.id)));
 const used=(u:UsageUser)=>u.actions>0||!!u.lastSeen;
 let totals=$derived.by(()=>{const u=usage?.users??[],c=usage?.companies??[];return {people:u.length,used:u.filter(used).length,online:u.filter(x=>x.devices>0).length,signIns:u.reduce((s,x)=>s+x.signIns,0),actions:c.reduce((s,x)=>s+x.actions,0),records:c.reduce((s,x)=>s+x.records,0),storage:c.reduce((s,x)=>s+x.storage,0)}});
 const n=(v:number)=>v.toLocaleString('en-IN');
 // Activity: every person's entries in every company's activity log, the master console's too, newest first; the search box finds a
 // person, an action or a detail. The app's own activity log shows a company only its own work in the app.
 const activitySize=50;
 let activity=$state<(Audit&{company?:string})[]>([]);let activityTotal=$state(0);let activityPage=$state(1);let activityBusy=$state(false);
 async function loadActivity(p=1){activityBusy=true;try{const r=await rootActivity(q.trim(),p,activitySize);activity=r.data??[];activityTotal=r.total??0;activityPage=p}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{activityBusy=false}}
 let activityTimer:ReturnType<typeof setTimeout>|undefined;
 $effect(()=>{if(view!=='activity')return;void q;void store.changes.root;clearTimeout(activityTimer);activityTimer=setTimeout(()=>void untrack(()=>loadActivity(1)),250);return()=>clearTimeout(activityTimer)});
</script>

{#snippet tile(label:string,value:string|number,note='')}<div class="grid gap-0.5 rounded-2xl border p-3"><div class="label">{label}</div><div {@attach fit} class="truncate text-2xl font-semibold tabular-nums">{value}</div>{#if note}<div class="label">{note}</div>{/if}</div>{/snippet}

<div class="grid gap-4">
 {#if usage}<div class="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-6">
  {@render tile('People',n(totals.people),`${n(totals.used)} used it in ${usage.days} days`)}
  {@render tile('Signed in now',n(totals.online),'On one device or more')}
  {@render tile('Sign-ins',n(totals.signIns),`In ${usage.days} days`)}
  {@render tile('Activity',n(totals.actions),'Activity-log entries')}
  {@render tile('Records',n(totals.records),'Every company, not deleted')}
  {@render tile('Uploads',bytes(totals.storage),logs?`Logs kept: ${bytes(logs.size)}`:'')}
 </div>{/if}
 <div class="flex flex-wrap items-center gap-2">
  <label class="relative min-w-60 flex-1"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><span class="sr-only">Search usage</span><Input class="pl-8" bind:value={q} placeholder="Name, email, username, company or address"/></label>
  <NativeSelect class="w-44" aria-label="Period" bind:value={days} onchange={()=>void load()}><option value={1}>Last day</option><option value={7}>Last 7 days</option><option value={30}>Last 30 days</option><option value={90}>Last 90 days</option><option value={366}>Last year</option></NativeSelect>
  <ToggleGroup.Root type="single" variant="outline" size="sm" value={view} onValueChange={v=>{if(v)view=v as typeof view}} aria-label="View">{#each [['people','People'],['companies','Companies'],['activity','Activity'],['logs','Kept logs']] as [v,l] (v)}<ToggleGroup.Item value={v}>{l}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
 </div>
 <div class="overflow-x-auto rounded-2xl border px-2">
  {#if !usage}<p class="label px-2 py-8 text-center">{loading?'Loading…':'Usage could not be read.'}</p>
  {:else if view==='people'}{#if people.length}<Table.Root class="data-table w-full"><thead><tr><th>Person</th><th>Company</th><th class="num">Sign-ins</th><th class="num">Activity</th><th class="num">Days used</th><th class="num">Devices now</th><th>Last used</th><th>Last action</th></tr></thead><tbody>
   {#each people as u (u.id)}<tr>
    <td><div class="font-medium">{u.name}{#if u.root}<Badge class="ml-1.5">Root</Badge>{/if}{#if !u.active}<Badge variant="outline" class="ml-1.5">Off</Badge>{/if}</div><div class="label">{u.email}{u.username?` · @${u.username}`:''}</div></td>
    <td><div>{u.company||'—'}</div><div class="label capitalize">{u.role} · joined {dateLabel(u.createdAt)}</div></td>
    <td class="num">{n(u.signIns)}</td><td class="num">{n(u.actions)}</td><td class="num">{n(u.activeDays)}</td>
    <td class="num">{#if u.devices}<Badge variant="outline">{u.devices}</Badge>{:else}—{/if}</td>
    <td class="whitespace-nowrap">{u.lastSeen?whenLabel(u.lastSeen):u.lastAt?whenLabel(u.lastAt):'—'}</td>
    <td>{#if u.lastAction}<div>{u.lastAction}</div><div class="label tabular-nums">{u.lastAt?whenLabel(u.lastAt):''}{u.lastIp?` · ${u.lastIp}`:''}</div>{:else}<span class="label">Nothing in {usage.days} days</span>{/if}</td>
   </tr>{/each}
  </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">No one matches.</p>{/if}
  {:else if view==='companies'}{#if companies.length}<Table.Root class="data-table w-full"><thead><tr><th>Company</th><th class="num">Team</th><th class="num">Records</th><th class="num">Uploads</th><th class="num">Activity</th><th>Last activity</th></tr></thead><tbody>
   {#each companies as c (c.id)}<tr>
    <td><div class="font-medium">{c.name}</div><div class="label">{c.owner||'No owner'}</div></td>
    <td class="num">{n(c.users)}</td><td class="num">{n(c.records)}</td><td class="num">{bytes(c.storage)}</td><td class="num">{n(c.actions)}</td>
    <td class="whitespace-nowrap">{c.lastAt?whenLabel(c.lastAt):'—'}</td>
   </tr>{/each}
  </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">No company matches.</p>{/if}
  {:else if view==='activity'}{#if activity.length}<Table.Root class="data-table w-full"><thead><tr><th>Time</th><th>Person</th><th>Company</th><th>Action</th><th>Details</th></tr></thead><tbody>
   {#each activity as a (a.id)}<tr>
    <td class="whitespace-nowrap">{whenLabel(a.at)}</td>
    <td><div class="font-medium">{a.actor||'—'}</div><div class="label">{a.actorEmail||a.actorRole||''}{a.ip?` · ${a.ip}`:''}</div></td>
    <td>{a.company||'—'}{#if a.master}<Badge variant="outline" class="ml-1.5">Master</Badge>{/if}</td>
    <td class="font-medium">{a.action}</td><td class="max-w-md"><div class="break-words">{a.detail}</div>{#if a.entity}<div class="label">{a.entity}</div>{/if}</td>
   </tr>{/each}
  </tbody></Table.Root>
   <div class="flex items-center justify-between gap-2 px-2 py-2"><span class="label">{n(activityTotal)} entries · page {activityPage}</span><div class="flex gap-2"><Button variant="outline" size="sm" disabled={activityBusy||activityPage===1} onclick={()=>loadActivity(activityPage-1)}>Previous</Button><Button variant="outline" size="sm" disabled={activityBusy||activityPage*activitySize>=activityTotal} onclick={()=>loadActivity(activityPage+1)}>Next</Button></div></div>
  {:else}<p class="label px-2 py-8 text-center">{activityBusy?'Loading…':'No activity matches.'}</p>{/if}
  {:else}<p class="label max-w-3xl px-2 pt-3">Every company's activity log is also kept on the server's disk, a file a day (one JSON line per entry: who, which company, what, when, from which address and what changed). Deleting a company or an account, or restoring a backup, never removes them. Download a day to keep it elsewhere.</p>
   {#if logs?.files.length}<Table.Root class="data-table w-full"><thead><tr><th>Day</th><th class="num">Size</th><th>Last entry</th><th class="text-right">Download</th></tr></thead><tbody>
    {#each logs.files as f (f.day)}<tr>
     <td class="font-medium">{dateLabel(f.day)}</td><td class="num">{bytes(f.size)}</td><td class="whitespace-nowrap">{whenLabel(f.updated)}</td>
     <td class="text-right"><Button variant="ghost" size="icon-sm" title="Download" aria-label={`Download the activity log of ${f.day}`} href={`/api/root/logs/${f.day}`} download><Download/></Button></td>
    </tr>{/each}
   </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">No activity is kept on disk yet.</p>{/if}
  {/if}
 </div>
</div>
