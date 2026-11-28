<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { ExternalLink, Play, SlidersHorizontal, Square, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import SettingToggle from './SettingToggle.svelte';
 import { api, type Reply } from '$lib/api';
 import { bytes, cores, stateLabels, stateTone, type CloudLimits, type CloudSite } from '$lib/cloud';
 import { whenLabel } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // AnnexOne Cloud (cloud.go) for root: every company's site, how much it uses, and its limits, which root sets per site (memory,
 // CPU and the internet reach a running site at once, as it restarts). Root also stops, starts and deletes any site.
 let {store,locked}:{store:WorkspaceStore;locked:(e:unknown)=>boolean}=$props();
 type RootCloudList = { sites: CloudSite[] | null; on: boolean; domain: string; limits: CloudLimits };
 let list=$state<RootCloudList|null>(null);let loading=$state(true);let busy=$state('');
 async function load(){loading=true;try{list=(await api<Reply<RootCloudList>>('/root/cloud')).data}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{loading=false}}
 $effect(()=>{void store.changes.root;untrack(()=>void load())});
 let sites=$derived(list?.sites??[]);
 let used=$derived(sites.reduce((t,s)=>({bw:t.bw+s.usage.bytes,disk:t.disk+s.usage.diskBytes,live:t.live+(s.state==='running'?1:0)}),{bw:0,disk:0,live:0}));
 async function act(s:CloudSite,call:()=>Promise<{message:string}>){busy=s.id;try{toast.success((await call()).message);await load()}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{busy=''}}
 let editing=$state<CloudSite|null>(null);let lim=$state<CloudLimits|null>(null);let removing=$state<CloudSite|null>(null);
 function edit(s:CloudSite){editing=s;lim={...s.limits}}
 async function save(e:SubmitEvent){e.preventDefault();if(!editing||!lim)return;const s=editing,l=lim;await act(s,()=>api<Reply<CloudSite>>(`/root/cloud/${s.id}`,'PATCH',{limits:{...l,diskMb:+l.diskMb,memoryMb:+l.memoryMb,cpuMilli:+l.cpuMilli,bandwidthGb:+l.bandwidthGb,uploadMb:+l.uploadMb,buildMinutes:+l.buildMinutes,requestsPerMinute:+l.requestsPerMinute}}));editing=null}
 const dot=(s:CloudSite)=>({ok:'bg-emerald-500',bad:'bg-red-500',busy:'bg-amber-500',idle:'bg-zinc-400'})[stateTone(s.state)];
</script>

<div class="grid gap-4">
 {#if list&&!list.on}<p class="rounded-xl border border-amber-200 bg-amber-50 px-4 py-3 text-amber-900">AnnexOne Cloud is off on this server: set CLOUD_URL and CLOUD_KEY (compose.production.yaml runs the runner).</p>{/if}
 <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
  {#each [['Sites',String(sites.length),list?.domain?`at *.${list.domain}`:''],['Live',String(used.live),'running now'],['Bandwidth',bytes(used.bw),'all sites, this month'],['Disk',bytes(used.disk),'all sites']] as [k,v,n] (k)}<div class="grid gap-1 rounded-xl border bg-white p-4 shadow-xs"><span class="label">{k}</span><span class="text-2xl font-semibold tracking-tight tabular-nums">{v}</span><span class="label">{n}</span></div>{/each}
 </div>
 {#if list}<p class="label">New sites get: {bytes(list.limits.diskMb<<20)} disk, {bytes(list.limits.memoryMb<<20)} memory, {cores(list.limits.cpuMilli)}, {list.limits.bandwidthGb} GB a month, {list.limits.uploadMb} MB uploads, {list.limits.buildMinutes}-minute builds (CLOUD_* in .env). Each account has one site; root any number.</p>{/if}
 <div class="overflow-x-auto rounded-xl border bg-white px-2 shadow-xs">{#if sites.length}<Table.Root class="data-table w-full"><thead><tr><th>Site</th><th>Company</th><th>State</th><th class="num">Bandwidth</th><th class="num">Disk</th><th>Limits</th><th>Made</th><th class="text-right">Manage</th></tr></thead><tbody>
  {#each sites as s (s.id)}<tr>
   <td><div class="font-medium" translate="no">{s.name}</div><a href={s.url} target="_blank" rel="noopener" class="label inline-flex items-center gap-1 hover:text-black" translate="no">{s.url.replace(/^https?:\/\//,'')}<ExternalLink class="size-3"/></a></td>
   <td translate="no">{s.company||'—'}</td>
   <td><span class="inline-flex items-center gap-1.5 whitespace-nowrap"><span class={['size-2 rounded-full',dot(s)]}></span>{stateLabels[s.state]}</span>{#if s.check?.label}<div class="label">{s.check.label} · v{s.liveVersion||s.version}</div>{/if}</td>
   <td class="num">{bytes(s.usage.bytes)}<div class="label">of {s.limits.bandwidthGb} GB</div></td>
   <td class="num">{bytes(s.usage.diskBytes)}<div class="label">of {bytes(s.limits.diskMb<<20)}</div></td>
   <td class="whitespace-nowrap"><div>{bytes(s.limits.memoryMb<<20)} · {cores(s.limits.cpuMilli)}</div><div class="label">{s.limits.egress?'Internet open':'No internet'}</div></td>
   <td class="whitespace-nowrap">{whenLabel(s.createdAt)}</td>
   <td><div class="flex justify-end gap-1">
    <Button size="sm" variant="outline" disabled={!!busy} onclick={()=>edit(s)}><SlidersHorizontal data-icon="inline-start"/>Limits</Button>
    {#if s.liveVersion>0}{#if s.state==='stopped'}<Button size="icon-sm" variant="ghost" title="Start" aria-label={`Start ${s.name}`} disabled={!!busy} onclick={()=>act(s,()=>api<Reply>(`/root/cloud/${s.id}/start`,'POST'))}><Play/></Button>{:else}<Button size="icon-sm" variant="ghost" title="Stop" aria-label={`Stop ${s.name}`} disabled={!!busy} onclick={()=>act(s,()=>api<Reply>(`/root/cloud/${s.id}/stop`,'POST'))}><Square/></Button>{/if}{/if}
    <Button size="icon-sm" variant="ghost" title="Delete" aria-label={`Delete ${s.name}`} disabled={!!busy} onclick={()=>removing=s}><Trash2/></Button>
   </div></td>
  </tr>{/each}
 </tbody></Table.Root>{:else}<p class="label px-2 py-10 text-center">{loading?'Loading…':'No site on AnnexOne Cloud yet.'}</p>{/if}</div>
</div>

<Dialog.Root open={!!editing} onOpenChange={o=>{if(!o)editing=null}}><Dialog.Content class="sm:max-w-lg">{#if editing&&lim}
 <Dialog.Header><Dialog.Title>Limits of {editing.name}</Dialog.Title><Dialog.Description>Memory, CPU and the internet apply at once (the site restarts); disk, uploads and build time at its next upload or build.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={save}>
  <div class="grid grid-cols-2 gap-3">
   <label class="field"><span class="label">Disk (MB)</span><Input type="number" min={50} max={200000} bind:value={lim.diskMb} required/></label>
   <label class="field"><span class="label">Memory (MB)</span><Input type="number" min={64} max={64000} bind:value={lim.memoryMb} required/></label>
   <label class="field"><span class="label">CPU (1000 = one core)</span><Input type="number" min={50} max={32000} step={50} bind:value={lim.cpuMilli} required/></label>
   <label class="field"><span class="label">Bandwidth (GB a month)</span><Input type="number" min={1} max={100000} bind:value={lim.bandwidthGb} required/></label>
   <label class="field"><span class="label">Upload (MB)</span><Input type="number" min={1} max={4000} bind:value={lim.uploadMb} required/></label>
   <label class="field"><span class="label">Build time (minutes)</span><Input type="number" min={1} max={120} bind:value={lim.buildMinutes} required/></label>
   <label class="field col-span-2"><span class="label">A visitor's requests a minute</span><Input type="number" min={10} max={100000} bind:value={lim.requestsPerMinute} required/></label>
  </div>
  <SettingToggle bind:checked={lim.egress} hint="Off: the site's server reaches nothing outside but AnnexOne's data for it. On: any address on the internet (payment gateways, outside APIs).">Internet for the site's server</SettingToggle>
  <Button type="submit" disabled={!!busy}>{busy?'Saving…':'Save limits'}</Button>
 </form>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!removing} onOpenChange={o=>{if(!o)removing=null}}><Dialog.Content class="sm:max-w-md">{#if removing}{@const s=removing}
 <Dialog.Header><Dialog.Title>Delete {s.name}?</Dialog.Title><Dialog.Description>It stops at once, and its files, builds and env values are removed for good. Its company can make a new site after.</Dialog.Description></Dialog.Header>
 <Button variant="destructive" disabled={!!busy} onclick={async()=>{await act(s,()=>api<Reply>(`/root/cloud/${s.id}`,'DELETE'));removing=null}}>Delete for good</Button>
{/if}</Dialog.Content></Dialog.Root>
