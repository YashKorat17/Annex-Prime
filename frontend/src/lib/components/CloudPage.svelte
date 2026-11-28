<script lang="ts">
 import { onMount, tick, untrack } from 'svelte';
 import { Tabs } from 'bits-ui';
 import { toast } from 'svelte-sonner';
 import { Activity, Check, Cloud, Code2, Copy, Cpu, ExternalLink, FileArchive, Globe, HardDrive, Hammer, KeyRound, Loader, Lock, MemoryStick, Play, Plus, RefreshCw, Rocket, Server, Settings2, Square, Terminal, Trash2, TriangleAlert, Upload, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Dialog from '$lib/components/ui/dialog';
 import { api, type Reply } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { desktop } from '$lib/desktop';
 import { lower, patterns, title } from '$lib/validate';
 import { bytes, cores, loadCloud, loadSite, stateLabels, stateTone, steps, uploadZip, type CloudList, type CloudSite } from '$lib/cloud';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // /cloud: the company's website on AnnexOne Cloud. AnnexOne Desktop uploads the project (Settings → Cloud); here, and there, the
 // site is followed through its steps (upload, check, build, live), started, stopped, given env values, its logs read and its
 // address changed. The owner and admins change it; everyone else reads. Root has any number of sites and picks one above.
 let {store,role}:{store:WorkspaceStore;role:string}=$props();
 const manager=$derived(['owner','admin'].includes(role)||!!store.user?.root);
 const tabs=[['overview','Overview',Activity],['logs','Logs',Terminal],['env','Environment',KeyRound],['settings','Settings',Settings2],['data','Data API',Code2]] as const;
 let tab=$derived(tabs.some(([v])=>v===route.query.get('tab'))?route.query.get('tab')!:'overview');
 let list=$state<CloudList|null>(null);let site=$state<CloudSite|null>(null);let loading=$state(true);let error=$state('');let busy=$state('');
 let chosen=$derived(route.query.get('site')??'');
 async function load(){error='';try{list=await loadCloud();const all=list.sites??[];const pick=all.find(s=>s.id===chosen)??all[0];site=pick?await loadSite(pick.id):null}catch(e){error=(e as Error).message}finally{loading=false}}
 onMount(load);
 // While a build runs (or a crashed server comes back) the site is read again every 3 seconds, and its open log with it.
 let polling=$derived(site&&['building','crashed'].includes(site.state)?site.id:'');
 $effect(()=>{const id=polling;if(!id)return;const t=setInterval(async()=>{try{const fresh=await loadSite(id);const was=site?.state;site=fresh;if(tab==='logs')void readLog();if(was==='building'&&fresh.state==='running')toast.success(`${fresh.name} is live`,{description:fresh.url,action:{label:'Open',onClick:()=>window.open(fresh.url,'_blank','noopener')}});else if(was==='building'&&fresh.state==='build_failed')toast.error('The build failed',{description:fresh.message})}catch{/* the next tick tries again */}},3000);return()=>clearInterval(t)});
 async function act(name:string,call:()=>Promise<Reply<CloudSite>|Reply<unknown>>){busy=name;try{const r=await call();toast.success(r.message);if(r.data&&typeof r.data==='object'&&'id' in (r.data as object))site={...site,...(r.data as CloudSite)};else await load()}catch(e){toast.error((e as Error).message)}finally{busy=''}}
 const post=(path:string,body?:unknown)=>api<Reply<CloudSite>>(`/cloud/sites/${site!.id}${path}`,'POST',body);

 // A new site: its name and address.
 let newName=$state('');let newSlug=$state('');let slugTouched=false;
 $effect(()=>{if(!slugTouched)newSlug=newName.toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-+|-+$/g,'').slice(0,40)});
 async function create(e:SubmitEvent){e.preventDefault();busy='create';try{const r=await api<Reply<CloudSite>>('/cloud/sites','POST',{name:newName,slug:newSlug});toast.success(r.message);creating=false;newName='';await load();go(`/cloud?site=${r.data.id}`,true)}catch(err){toast.error((err as Error).message)}finally{busy=''}}
 let creating=$state(false);

 // A .zip from this browser; AnnexOne Desktop zips a folder itself and leaves node_modules out.
 let progress=$state<number|null>(null);let dragging=$state(false);
 async function upload(file:File|undefined){if(!file||!site||!list)return;if(!/\.zip$/i.test(file.name)){toast.error('Choose a .zip of the project folder');return}
  progress=0;try{site=await uploadZip(site.id,file,list.partBytes,p=>progress=p);if(site.check?.errors?.length)toast.error('The check found a problem',{description:site.check.errors[0]});else toast.success(site.message)}catch(e){toast.error((e as Error).message)}finally{progress=null}}

 // Logs: the build's, or the server's last lines; the terminal keeps to its bottom.
 let logKind=$state<'build'|'run'>('build');let logText=$state('');let logBox=$state<HTMLPreElement>();
 async function readLog(){if(!site)return;try{const r=await api<Reply<{text:string}>>(`/cloud/sites/${site.id}/logs?kind=${logKind}&tail=600`);const stick=!logBox||logBox.scrollHeight-logBox.scrollTop-logBox.clientHeight<40;logText=r.data.text;if(stick){await tick();logBox?.scrollTo({top:logBox.scrollHeight})}}catch(e){logText=(e as Error).message}}
 let siteId=$derived(site?.id??'');
 $effect(()=>{if(tab==='logs'&&siteId){void logKind;void untrack(readLog)}});

 // Env: names kept on the server with their values sealed; a blank value keeps the one kept, a new one replaces it.
 let env=$state<{name:string;value:string;kept:boolean}[]>([]);
 // Read again only when the site or its names change, not on every refresh while it builds.
 let envKey=$derived(site?`${site.id}:${(site.env??[]).join(',')}`:'');
 $effect(()=>{void envKey;env=untrack(()=>(site?.env??[]).map(name=>({name,value:'',kept:true})))});
 const saveEnv=()=>act('env',()=>api<Reply<CloudSite>>(`/cloud/sites/${site!.id}`,'PATCH',{env:env.filter(e=>e.name.trim()).map(e=>({name:e.name.trim().toUpperCase(),value:e.value,keep:e.kept&&!e.value}))}));

 // Settings: name and address.
 let editName=$state('');let editSlug=$state('');
 let named=$derived(site?`${site.id}
${site.name}
${site.slug}`:'');
 $effect(()=>{void named;untrack(()=>{editName=site?.name??'';editSlug=site?.slug??''})});
 let removing=$state(false);let confirmText=$state('');

 let st=$derived(site?steps(site):steps(null));
 let tone=$derived(site?stateTone(site.state):'idle');
 const host=(url:string)=>url.replace(/^https?:\/\//,'');
 const secure=(url:string)=>url.startsWith('https://');
 const pct=(used:number,most:number)=>most>0?Math.min(100,Math.round(used/most*100)):0;
 let bw=$derived(site?{used:site.usage.bytes,most:site.limits.bandwidthGb*(1<<30)}:{used:0,most:1});
 let disk=$derived(site?{used:site.run?.disk??site.usage.diskBytes,most:site.limits.diskMb*(1<<20)}:{used:0,most:1});
 const canBuild=$derived(!!site&&!!site.check&&!(site.check.errors?.length)&&site.state!=='building'&&site.version>0&&(site.buildVersion!==site.version||site.state==='build_failed'||site.state==='checked'));
 async function copy(text:string){try{await navigator.clipboard.writeText(text);toast.success('Copied')}catch{toast.error('Copying is blocked in this browser')}}
 const intro:{icon:typeof Cloud;head:string;text:string}[]=[{icon:Upload,head:'Upload',text:'Pick the project folder in AnnexOne Desktop → Cloud.'},{icon:Check,head:'Check',text:'We find the framework and how it builds and runs.'},{icon:Hammer,head:'Build',text:'One click: installed and built in a sandbox, with its log.'},{icon:Globe,head:'Live',text:'On its own address with HTTPS, like a small private server.'}];
 const sample=`// In the browser, on your site's own address:
const { data: products, next } = await fetch('/_annex/products?limit=24').then(r => r.json());
const { data: company } = await fetch('/_annex/company').then(r => r.json());

// In your server (Next.js route, SvelteKit load, Express…):
const res = await fetch(process.env.ANNEX_DATA_URL + '/products?q=ring', {
  headers: { Authorization: 'Bearer ' + process.env.ANNEX_SITE_TOKEN },
});`;
</script>

{#snippet meter(label:string,Icon:typeof Cloud,used:string,most:string,percent:number,note:string)}
 <div class="grid gap-2.5 rounded-xl border bg-white p-4 shadow-xs">
  <div class="flex items-center justify-between gap-2"><span class="flex items-center gap-2 text-[13px] font-medium text-muted-foreground"><Icon class="size-4"/>{label}</span>{#if percent>=0}<span class={['text-xs font-medium tabular-nums',percent>=90?'text-red-600':percent>=70?'text-amber-600':'text-muted-foreground']}>{percent}%</span>{/if}</div>
  <div class="flex items-baseline gap-1.5"><span class="text-2xl font-semibold tracking-tight tabular-nums">{used}</span><span class="label">{most}</span></div>
  {#if percent>=0}<div class="h-1.5 overflow-hidden rounded-full bg-zinc-100"><div class={['h-full rounded-full transition-[width] duration-700',percent>=90?'bg-red-500':percent>=70?'bg-amber-500':'bg-zinc-900']} style={`width:${Math.max(percent,2)}%`}></div></div>{/if}
  <span class="label">{note}</span>
 </div>
{/snippet}

{#snippet addressPill(url:string)}
 <a href={url} target="_blank" rel="noopener" class="group inline-flex max-w-full min-w-0 items-center gap-2 rounded-full border border-zinc-200 bg-zinc-100/80 py-1.5 pr-3 pl-2.5 text-[13px] text-zinc-700 shadow-inner transition hover:bg-zinc-200/70" title="Open the site">
  {#if secure(url)}<Lock class="size-3.5 shrink-0 text-zinc-500"/>{:else}<TriangleAlert class="size-3.5 shrink-0 text-amber-600"/>{/if}
  <span class="truncate font-medium" translate="no">{host(url)}</span><ExternalLink class="size-3.5 shrink-0 text-zinc-400 transition group-hover:text-zinc-700"/>
 </a>
{/snippet}

<div class="grid gap-6">
 <!-- Page head -->
 <div class="flex flex-wrap items-end justify-between gap-4">
  <div class="flex items-center gap-3.5">
   <span class="relative grid size-12 place-items-center rounded-2xl bg-zinc-950 text-white shadow-lg shadow-zinc-950/20"><Cloud class="size-6"/><span class="absolute -right-0.5 -bottom-0.5 size-3 rounded-full border-2 border-white bg-emerald-500"></span></span>
   <div><h2 class="text-2xl font-semibold tracking-tight">AnnexOne Cloud</h2><p class="label text-[13px]">Your own website on AnnexOne's servers: Next.js, SvelteKit, Nuxt, Astro, Vite, any Node server or plain HTML.</p></div>
  </div>
  <div class="flex flex-wrap items-center gap-2">
   {#if list&&(list.sites?.length??0)>1}<NativeSelect size="sm" aria-label="Site" value={site?.id??''} onchange={e=>{go(`/cloud?site=${e.currentTarget.value}`,true);void load()}}>{#each list.sites??[] as s (s.id)}<option value={s.id}>{s.name} · {s.slug}</option>{/each}</NativeSelect>{/if}
   {#if list&&manager&&list.left!==0&&(list.sites?.length??0)>0}<Button variant="outline" size="sm" onclick={()=>creating=true}><Plus data-icon="inline-start"/>New site</Button>{/if}
   {#if list}<span class="inline-flex items-center gap-1.5 rounded-full border bg-white px-2.5 py-1 text-xs text-muted-foreground shadow-xs">{list.max<0?'Any number of sites (root)':`${list.max} site an account`}</span>{/if}
  </div>
 </div>

 {#if loading}
  <div class="grid gap-4"><div class="h-48 animate-pulse rounded-2xl bg-zinc-100"></div><div class="grid grid-cols-2 gap-3 lg:grid-cols-4">{#each [0,1,2,3] as i (i)}<div class="h-32 animate-pulse rounded-xl bg-zinc-100"></div>{/each}</div></div>
 {:else if error}<div class="rounded-xl border border-red-200 bg-red-50 p-4 text-red-900" role="alert">{error}</div>
 {:else if list&&!list.on}<div class="grid gap-2 rounded-2xl border bg-white p-6 shadow-xs"><p class="font-semibold">AnnexOne Cloud is not switched on for this server yet</p><p class="label text-[13px]">The server needs its cloud runner (CLOUD_URL and CLOUD_KEY in its settings). Ask AnnexOne, or your server's administrator.</p></div>
 {:else if !site}
  <!-- No site yet: what it is, and the form to make one. -->
  <div class="relative overflow-hidden rounded-3xl border bg-white shadow-sm">
   <div class="pointer-events-none absolute inset-0 bg-[radial-gradient(40rem_18rem_at_85%_-10%,rgb(16_185_129/0.10),transparent),radial-gradient(36rem_18rem_at_0%_110%,rgb(99_102_241/0.10),transparent)]"></div>
   <div class="pointer-events-none absolute inset-0 [background-image:linear-gradient(rgb(0_0_0/0.035)_1px,transparent_1px),linear-gradient(90deg,rgb(0_0_0/0.035)_1px,transparent_1px)] [background-size:28px_28px] [mask-image:linear-gradient(to_bottom,black,transparent_75%)]"></div>
   <div class="relative grid gap-8 p-6 md:grid-cols-[1.2fr_1fr] md:p-10">
    <div class="grid content-start gap-5">
     <span class="inline-flex w-fit items-center gap-1.5 rounded-full border bg-white/80 px-2.5 py-1 text-xs font-medium shadow-xs backdrop-blur"><Rocket class="size-3.5"/>Deploy in four steps</span>
     <h3 class="text-3xl font-semibold tracking-tight text-balance md:text-4xl">Put your shop's website live on its own address.</h3>
     <p class="max-w-prose text-[15px] leading-relaxed text-muted-foreground">Build it your way, with its own backend and database, and upload it from AnnexOne Desktop. We check it, build it in a sandbox and run it like a small private server, with HTTPS. Your products and company details come from AnnexOne, live.</p>
     <ol class="grid gap-3 sm:grid-cols-2">
      {#each intro as step,i (step.head)}
       <li class="flex gap-3 rounded-xl border bg-white/70 p-3 backdrop-blur"><span class="grid size-8 shrink-0 place-items-center rounded-lg bg-zinc-950 text-xs font-semibold text-white">{i+1}</span><span class="grid gap-0.5"><span class="flex items-center gap-1.5 text-sm font-medium"><step.icon class="size-3.5"/>{step.head}</span><span class="label">{step.text}</span></span></li>
      {/each}
     </ol>
    </div>
    {#if manager&&list&&list.left!==0}
     <form class="grid content-start gap-4 rounded-2xl border bg-white p-5 shadow-sm" onsubmit={create}>
      <div><h3 class="font-semibold">Create your site</h3><p class="label">{list.max<0?'Root makes any number of sites.':'Your account has one site; upload new versions to it any time.'}</p></div>
      <label class="field"><span class="label">Name</span><Input bind:value={newName} required minlength={2} maxlength={80} oninput={title} placeholder="Shree Ram Jewellers"/></label>
      <label class="field"><span class="label">Address</span><span class="flex items-center gap-1.5 rounded-md border bg-white pr-2.5 shadow-xs focus-within:ring-3 focus-within:ring-ring/20"><span class="pl-2.5 text-muted-foreground"><Lock class="size-3.5"/></span><input bind:value={newSlug} oninput={e=>{slugTouched=true;lower(e)}} required minlength={3} maxlength={40} pattern={patterns.slug} autocapitalize="none" autocomplete="off" spellcheck="false" placeholder="shreeram" class="h-9 min-w-0 flex-1 bg-transparent text-sm outline-none" aria-label="Address"/><span class="label shrink-0">.{list.domain||'domain'}</span></span></label>
      <Button type="submit" disabled={busy==='create'}>{#if busy==='create'}<Loader class="animate-spin" data-icon="inline-start"/>Creating…{:else}<Rocket data-icon="inline-start"/>Create site{/if}</Button>
      <p class="label">Limits: {bytes(list.limits.diskMb<<20)} disk, {bytes(list.limits.memoryMb<<20)} memory, {cores(list.limits.cpuMilli)}, {list.limits.bandwidthGb} GB a month.</p>
     </form>
    {:else if !manager}<div class="grid content-center gap-2 rounded-2xl border bg-white/80 p-5"><p class="font-medium">No site yet</p><p class="label">Your company's owner or an admin makes it.</p></div>{/if}
   </div>
  </div>
 {:else}
  <!-- The site: its address, state and what to do next. -->
  <section class="relative overflow-hidden rounded-3xl border bg-white shadow-sm">
   <div class={['pointer-events-none absolute inset-x-0 top-0 h-40 opacity-70',tone==='ok'?'bg-[radial-gradient(50rem_10rem_at_20%_-40%,rgb(16_185_129/0.16),transparent)]':tone==='bad'?'bg-[radial-gradient(50rem_10rem_at_20%_-40%,rgb(239_68_68/0.14),transparent)]':tone==='busy'?'bg-[radial-gradient(50rem_10rem_at_20%_-40%,rgb(245_158_11/0.16),transparent)]':'bg-[radial-gradient(50rem_10rem_at_20%_-40%,rgb(113_113_122/0.12),transparent)]']}></div>
   <div class="relative grid gap-6 p-5 md:p-7">
    <div class="flex flex-wrap items-start justify-between gap-4">
     <div class="flex min-w-0 items-center gap-4">
      <span class="grid size-14 shrink-0 place-items-center rounded-2xl bg-gradient-to-br from-zinc-800 to-black text-xl font-semibold text-white shadow-md" translate="no">{site.name.slice(0,1)}</span>
      <div class="grid min-w-0 gap-1.5">
       <div class="flex flex-wrap items-center gap-2.5"><h3 class="truncate text-xl font-semibold tracking-tight md:text-2xl" translate="no">{site.name}</h3>
        <span class={['inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium ring-1 ring-inset',tone==='ok'?'bg-emerald-50 text-emerald-700 ring-emerald-600/20':tone==='bad'?'bg-red-50 text-red-700 ring-red-600/20':tone==='busy'?'bg-amber-50 text-amber-700 ring-amber-600/20':'bg-zinc-50 text-zinc-600 ring-zinc-500/20']}><span class="relative flex size-2">{#if tone==='ok'||tone==='busy'}<span class={['absolute inline-flex size-full animate-ping rounded-full opacity-60',tone==='ok'?'bg-emerald-500':'bg-amber-500']}></span>{/if}<span class={['relative inline-flex size-2 rounded-full',tone==='ok'?'bg-emerald-500':tone==='bad'?'bg-red-500':tone==='busy'?'bg-amber-500':'bg-zinc-400']}></span></span>{stateLabels[site.state]}</span>
       </div>
       {@render addressPill(site.url)}
      </div>
     </div>
     {#if manager}<div class="flex flex-wrap items-center gap-2">
      {#if site.liveVersion>0&&site.state!=='stopped'}<Button variant="outline" disabled={!!busy} onclick={()=>act('restart',()=>post('/start'))}>{#if busy==='restart'}<Loader class="animate-spin" data-icon="inline-start"/>{:else}<RefreshCw data-icon="inline-start"/>{/if}Restart</Button>
       <Button variant="outline" disabled={!!busy} onclick={()=>act('stop',()=>post('/stop'))}><Square data-icon="inline-start"/>Stop</Button>{/if}
      {#if site.liveVersion>0&&site.state==='stopped'}<Button variant="outline" disabled={!!busy} onclick={()=>act('start',()=>post('/start'))}><Play data-icon="inline-start"/>Start</Button>{/if}
      {#if canBuild}<Button disabled={!!busy} onclick={()=>act('build',()=>post('/build'))}>{#if busy==='build'}<Loader class="animate-spin" data-icon="inline-start"/>{:else}<Hammer data-icon="inline-start"/>{/if}Build version {site.version}</Button>
      {:else if site.state==='running'}<Button href={site.url} target="_blank" rel="noopener"><ExternalLink data-icon="inline-start"/>Open site</Button>{/if}
     </div>{/if}
    </div>

    <!-- The four steps of the newest version. -->
    <ol class="grid grid-cols-2 gap-3 md:grid-cols-4" aria-label="Steps">
     {#each st as s,i (s.key)}
      <li class={['relative grid gap-1 rounded-2xl border p-3.5 transition',s.state==='now'?'border-zinc-900 bg-white shadow-md':s.state==='failed'?'border-red-200 bg-red-50/60':s.state==='done'?'bg-zinc-50/70':'border-dashed bg-white/60']}>
       <span class="flex items-center gap-2.5">
        <span class={['grid size-7 shrink-0 place-items-center rounded-full text-xs font-semibold',s.state==='done'?'bg-zinc-900 text-white':s.state==='now'?'bg-white text-zinc-900 ring-2 ring-zinc-900':s.state==='failed'?'bg-red-600 text-white':'bg-zinc-100 text-zinc-400']}>{#if s.state==='done'}<Check class="size-4"/>{:else if s.state==='failed'}<X class="size-4"/>{:else if s.state==='now'&&site.state==='building'&&s.key==='build'}<Loader class="size-4 animate-spin"/>{:else}{i+1}{/if}</span>
        <span class="text-sm font-semibold">{s.label}</span>
       </span>
       <span class="label truncate pl-9.5">{s.note}</span>
      </li>
     {/each}
    </ol>
    {#if site.message}<p class={['flex items-start gap-2 rounded-xl px-3.5 py-2.5 text-[13px]',tone==='bad'?'bg-red-50 text-red-900':tone==='ok'?'bg-emerald-50 text-emerald-900':'bg-zinc-50 text-zinc-700']}>{#if tone==='bad'}<TriangleAlert class="mt-0.5 size-4 shrink-0"/>{:else if tone==='ok'}<Rocket class="mt-0.5 size-4 shrink-0"/>{:else}<Activity class="mt-0.5 size-4 shrink-0"/>{/if}<span class="min-w-0 break-words">{site.message}</span></p>{/if}
   </div>
  </section>

  <!-- Usage against the site's limits. -->
  <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
   {@render meter('Bandwidth',Activity,bytes(bw.used),`of ${site.limits.bandwidthGb} GB`,pct(bw.used,bw.most),`This month · ${site.usage.requests.toLocaleString('en-IN')} requests`)}
   {@render meter('Disk',HardDrive,bytes(disk.used),`of ${bytes(disk.most)}`,pct(disk.used,disk.most),'Files, packages and build')}
   {@render meter('Memory',MemoryStick,bytes(site.limits.memoryMb<<20),'a server',-1,site.check?.mode==='static'?'Static pages: no server needed':`Restarts if it runs out${site.run?.restarts?` · restarted ${site.run.restarts}×`:''}`)}
   {@render meter('CPU',Cpu,cores(site.limits.cpuMilli),'',-1,`Builds up to ${site.limits.buildMinutes} min · ${site.limits.egress?'Internet open':'No internet (AnnexOne data only)'}`)}
  </div>

  <Tabs.Root value={tab} onValueChange={v=>go(`/cloud?tab=${v}${site?`&site=${site.id}`:''}`,true)} class="grid gap-4">
   <Tabs.List class="no-scrollbar flex w-fit max-w-full gap-1 overflow-x-auto rounded-xl border bg-zinc-100/80 p-1" aria-label="Site">
    {#each tabs as [value,label,Icon] (value)}<Tabs.Trigger {value} class="inline-flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-[13px] font-medium text-muted-foreground transition hover:text-zinc-900 data-[state=active]:bg-white data-[state=active]:text-zinc-900 data-[state=active]:shadow-sm"><Icon class="size-3.5"/>{label}</Tabs.Trigger>{/each}
   </Tabs.List>

   <Tabs.Content value="overview" class="grid gap-4 lg:grid-cols-[1.4fr_1fr]">
    <!-- What the check found of the newest upload. -->
    <div class="grid content-start gap-4 rounded-2xl border bg-white p-5 shadow-xs">
     <div class="flex items-center justify-between gap-2"><h3 class="flex items-center gap-2 font-semibold"><Server class="size-4"/>Project</h3>{#if site.check}<span class="label">Checked {new Date(site.check.at).toLocaleString('en-IN',{dateStyle:'medium',timeStyle:'short'})}</span>{/if}</div>
     {#if !site.check}<p class="label text-[13px]">Nothing uploaded yet. Upload the project's folder from AnnexOne Desktop, or a .zip of it here.</p>
     {:else}
      <div class="flex flex-wrap gap-2">
       <span class="inline-flex items-center gap-1.5 rounded-lg bg-zinc-900 px-2.5 py-1 text-xs font-medium text-white">{site.check.label||'Unknown'}</span>
       <span class="inline-flex items-center rounded-lg border px-2.5 py-1 text-xs">{site.check.mode==='node'?'Node server':site.check.mode==='static'?'Static pages':'—'}</span>
       {#if site.check.manager}<span class="inline-flex items-center rounded-lg border px-2.5 py-1 text-xs">{site.check.manager}</span>{/if}
       <span class="inline-flex items-center rounded-lg border px-2.5 py-1 text-xs tabular-nums">{site.check.files.toLocaleString('en-IN')} files · {bytes(site.check.bytes)}</span>
       {#if site.check.node}<span class="inline-flex items-center rounded-lg border px-2.5 py-1 text-xs">Node {site.check.node}</span>{/if}
      </div>
      <dl class="grid gap-2">
       {#each [['Install',site.check.install],['Build',site.check.build],['Start',site.check.start],['Serves',site.check.output]].filter(([,v])=>v) as [k,v] (k)}<div class="grid gap-1 sm:grid-cols-[6rem_1fr] sm:items-center"><dt class="label">{k}</dt><dd class="min-w-0 truncate rounded-lg bg-zinc-950 px-3 py-1.5 font-mono text-xs text-zinc-100" translate="no">{v}</dd></div>{/each}
      </dl>
      {#if site.check.errors?.length}<ul class="grid gap-1.5">{#each site.check.errors as e (e)}<li class="flex items-start gap-2 rounded-lg bg-red-50 px-3 py-2 text-[13px] text-red-900"><X class="mt-0.5 size-4 shrink-0"/>{e}</li>{/each}</ul>{/if}
      {#if site.check.warnings?.length}<ul class="grid gap-1.5">{#each site.check.warnings as w (w)}<li class="flex items-start gap-2 rounded-lg bg-amber-50 px-3 py-2 text-[13px] text-amber-900"><TriangleAlert class="mt-0.5 size-4 shrink-0"/>{w}</li>{/each}</ul>{/if}
     {/if}
    </div>
    <!-- Uploading a new version. -->
    {#if manager}<div class="grid content-start gap-3">
     <label class={['relative grid cursor-pointer place-items-center gap-2 rounded-2xl border-2 border-dashed p-8 text-center transition',dragging?'border-zinc-900 bg-zinc-50':'border-zinc-200 bg-white hover:border-zinc-400 hover:bg-zinc-50/60',(progress!==null||site.state==='building')&&'pointer-events-none opacity-70']} ondragover={e=>{e.preventDefault();dragging=true}} ondragleave={()=>dragging=false} ondrop={e=>{e.preventDefault();dragging=false;void upload(e.dataTransfer?.files[0])}}>
      <span class="grid size-12 place-items-center rounded-2xl bg-zinc-100"><FileArchive class="size-6 text-zinc-700"/></span>
      {#if progress!==null}<span class="font-medium">Uploading… {Math.round(progress*100)}%</span><span class="h-1.5 w-full max-w-60 overflow-hidden rounded-full bg-zinc-100"><span class="block h-full rounded-full bg-zinc-900 transition-[width]" style={`width:${Math.round(progress*100)}%`}></span></span>
      {:else}<span class="font-medium">Drop a .zip of the project</span><span class="label">or click to choose one · up to {site.limits.uploadMb} MB · leave node_modules out</span>{/if}
      <input type="file" accept=".zip,application/zip" class="sr-only" onchange={e=>{void upload(e.currentTarget.files?.[0]);e.currentTarget.value=''}}/>
     </label>
     <div class="flex items-start gap-3 rounded-2xl border bg-gradient-to-br from-zinc-50 to-white p-4">
      <Upload class="mt-0.5 size-4 shrink-0"/>
      <div class="grid gap-2"><p class="text-[13px]"><span class="font-medium">Easier from AnnexOne Desktop:</span> <span class="text-muted-foreground">pick the folder and it zips it, leaves node_modules and .env files out, uploads, checks and builds, with each step on screen.</span></p>
       {#if desktop}<Button size="sm" variant="outline" class="w-fit" onclick={()=>desktop?.settings('cloud')}><Cloud data-icon="inline-start"/>Open Cloud in AnnexOne Desktop</Button>{:else}<Button size="sm" variant="outline" class="w-fit" href="/downloads">Get AnnexOne Desktop</Button>{/if}</div>
     </div>
    </div>{/if}
   </Tabs.Content>

   <Tabs.Content value="logs" class="grid gap-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
     <div class="inline-flex rounded-lg border bg-zinc-100/80 p-0.5">{#each [['build','Build log'],['run','Server log']] as [k,label] (k)}<button type="button" class={['rounded-md px-3 py-1 text-[13px] font-medium transition',logKind===k?'bg-white shadow-sm':'text-muted-foreground hover:text-zinc-900']} onclick={()=>logKind=k as 'build'|'run'}>{label}</button>{/each}</div>
     <div class="flex items-center gap-2">{#if site.state==='building'}<span class="inline-flex items-center gap-1.5 text-xs text-amber-700"><span class="size-1.5 animate-pulse rounded-full bg-amber-500"></span>Live</span>{/if}<Button size="sm" variant="outline" onclick={readLog}><RefreshCw data-icon="inline-start"/>Refresh</Button><Button size="sm" variant="ghost" onclick={()=>copy(logText)}><Copy data-icon="inline-start"/>Copy</Button></div>
    </div>
    <div class="overflow-hidden rounded-2xl border border-zinc-800 bg-zinc-950 shadow-lg">
     <div class="flex items-center gap-1.5 border-b border-zinc-800 px-4 py-2.5"><span class="size-2.5 rounded-full bg-zinc-700"></span><span class="size-2.5 rounded-full bg-zinc-700"></span><span class="size-2.5 rounded-full bg-zinc-700"></span><span class="ml-2 font-mono text-[11px] text-zinc-500">{logKind==='build'?`build · version ${site.buildVersion||site.version}`:`${site.slug} · server`}</span></div>
     <pre bind:this={logBox} class="h-[28rem] overflow-auto p-4 font-mono text-[12px] leading-relaxed whitespace-pre-wrap text-zinc-200" translate="no">{logText||'Loading…'}</pre>
    </div>
   </Tabs.Content>

   <Tabs.Content value="env" class="grid gap-3">
    <div class="grid gap-4 rounded-2xl border bg-white p-5 shadow-xs">
     <div><h3 class="flex items-center gap-2 font-semibold"><KeyRound class="size-4"/>Environment variables</h3><p class="label text-[13px]">Secrets and settings your site reads: payment keys, API keys, NEXT_PUBLIC_… Values are kept sealed and never shown again; they are set while building and running. Restart (or build again for build-time values) after a change.</p></div>
     {#if env.length}<div class="grid gap-2">{#each env as e,i (i)}<div class="grid grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)_auto] items-center gap-2">
      <Input value={e.name} oninput={ev=>{env[i].name=ev.currentTarget.value.toUpperCase().replace(/[^A-Z0-9_]/g,'_')}} placeholder="NAME" class="font-mono text-xs" disabled={!manager} aria-label="Name"/>
      <Input type="password" bind:value={env[i].value} placeholder={e.kept?'•••••••• kept':'Value'} class="font-mono text-xs" disabled={!manager} autocomplete="off" aria-label={`Value of ${e.name}`}/>
      {#if manager}<Button variant="ghost" size="icon" aria-label={`Remove ${e.name}`} onclick={()=>env.splice(i,1)}><Trash2/></Button>{/if}
     </div>{/each}</div>{:else}<p class="label rounded-xl bg-zinc-50 px-3 py-6 text-center">No variables yet.</p>{/if}
     <p class="label">Set by AnnexOne Cloud, not here: PORT (3000), ANNEX_DATA_URL, ANNEX_SITE_TOKEN, ANNEX_SITE_URL, NODE_ENV.</p>
     {#if manager}<div class="flex flex-wrap gap-2"><Button variant="outline" onclick={()=>env.push({name:'',value:'',kept:false})}><Plus data-icon="inline-start"/>Add variable</Button><Button disabled={busy==='env'} onclick={saveEnv}>{busy==='env'?'Saving…':'Save variables'}</Button></div>{/if}
    </div>
   </Tabs.Content>

   <Tabs.Content value="settings" class="grid gap-4 lg:grid-cols-2">
    <form class="grid content-start gap-4 rounded-2xl border bg-white p-5 shadow-xs" onsubmit={e=>{e.preventDefault();void act('save',()=>api<Reply<CloudSite>>(`/cloud/sites/${site!.id}`,'PATCH',{name:editName,slug:editSlug}))}}>
     <h3 class="flex items-center gap-2 font-semibold"><Settings2 class="size-4"/>Name and address</h3>
     <label class="field"><span class="label">Name</span><Input bind:value={editName} required minlength={2} maxlength={80} oninput={title} disabled={!manager}/></label>
     <label class="field"><span class="label">Address (the old one stops opening at once)</span><span class="flex items-center gap-1.5 rounded-md border bg-white pr-2.5 shadow-xs"><span class="pl-2.5 text-muted-foreground"><Lock class="size-3.5"/></span><input bind:value={editSlug} oninput={lower} required minlength={3} maxlength={40} pattern={patterns.slug} disabled={!manager} class="h-9 min-w-0 flex-1 bg-transparent text-sm outline-none" aria-label="Address"/><span class="label shrink-0">.{list?.domain}</span></span></label>
     {#if manager}<Button type="submit" class="w-fit" disabled={busy==='save'}>{busy==='save'?'Saving…':'Save'}</Button>{/if}
    </form>
    <div class="grid content-start gap-4">
     <div class="grid gap-3 rounded-2xl border bg-white p-5 shadow-xs">
      <h3 class="flex items-center gap-2 font-semibold"><Server class="size-4"/>Limits</h3>
      <dl class="grid grid-cols-2 gap-x-4 gap-y-2.5 text-[13px]">{#each [['Disk',bytes(site.limits.diskMb<<20)],['Memory',bytes(site.limits.memoryMb<<20)],['CPU',cores(site.limits.cpuMilli)],['Bandwidth',`${site.limits.bandwidthGb} GB a month`],['Upload',`${site.limits.uploadMb} MB`],['Build time',`${site.limits.buildMinutes} minutes`],['A visitor',`${site.limits.requestsPerMinute} requests a minute`],['Internet',site.limits.egress?'Open':'AnnexOne data only']] as [k,v] (k)}<div class="grid gap-0.5"><dt class="label">{k}</dt><dd class="font-medium">{v}</dd></div>{/each}</dl>
      <p class="label">AnnexOne sets these. Ask through Customer care → Problems for more.</p>
     </div>
     {#if manager}<div class="grid gap-3 rounded-2xl border border-red-200 bg-red-50/40 p-5">
      <h3 class="font-semibold text-red-900">Delete this site</h3><p class="label text-[13px]">Stops it and removes its files, builds and env values for good. Its address opens nothing after.</p>
      <Button variant="destructive" class="w-fit" onclick={()=>{removing=true;confirmText=''}}><Trash2 data-icon="inline-start"/>Delete site</Button>
     </div>{/if}
    </div>
   </Tabs.Content>

   <Tabs.Content value="data" class="grid gap-4 lg:grid-cols-[1fr_1.2fr]">
    <div class="grid content-start gap-3 rounded-2xl border bg-white p-5 shadow-xs">
     <h3 class="flex items-center gap-2 font-semibold"><Code2 class="size-4"/>Your products and company, live</h3>
     <p class="label text-[13px]">Your site reads only your public products (Products → Change catalog) and your business details from AnnexOne, read only. Orders, payments and accounts are your site's own.</p>
     <ul class="grid gap-1.5 font-mono text-xs" translate="no">{#each [['GET','/_annex/company'],['GET','/_annex/products?q=&category=&metal=&limit=&after='],['GET','/_annex/products/<id>'],['GET','/_annex/categories'],['GET','/_annex/images/<id>?size=thumb']] as [m,p] (p)}<li class="flex items-center gap-2 rounded-lg border bg-zinc-50 px-2.5 py-1.5"><span class="rounded bg-emerald-600 px-1.5 py-0.5 text-[10px] font-semibold text-white">{m}</span><span class="truncate">{p}</span></li>{/each}</ul>
    </div>
    <div class="overflow-hidden rounded-2xl border border-zinc-800 bg-zinc-950 shadow-lg"><div class="flex items-center justify-between border-b border-zinc-800 px-4 py-2"><span class="font-mono text-[11px] text-zinc-500">example.js</span><button type="button" class="text-zinc-400 hover:text-white" aria-label="Copy the example" onclick={()=>copy(sample)}><Copy class="size-3.5"/></button></div><pre class="overflow-x-auto p-4 font-mono text-[12px] leading-relaxed text-zinc-200" translate="no">{sample}</pre></div>
   </Tabs.Content>
  </Tabs.Root>
 {/if}
</div>

<Dialog.Root bind:open={creating}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>New site</Dialog.Title><Dialog.Description>Root makes any number of sites. Each gets its own address and limits.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={create}>
  <label class="field"><span class="label">Name</span><Input bind:value={newName} required minlength={2} maxlength={80} oninput={title}/></label>
  <label class="field"><span class="label">Address</span><span class="flex items-center gap-1.5"><Input bind:value={newSlug} oninput={e=>{slugTouched=true;lower(e)}} required minlength={3} maxlength={40} pattern={patterns.slug} autocapitalize="none"/><span class="label shrink-0">.{list?.domain}</span></span></label>
  <Button type="submit" disabled={busy==='create'}>{busy==='create'?'Creating…':'Create site'}</Button>
 </form>
</Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={removing}><Dialog.Content class="sm:max-w-md">{#if site}{@const s=site}
 <Dialog.Header><Dialog.Title>Delete {s.name}?</Dialog.Title><Dialog.Description>It stops at once and its files, builds and env values are removed for good. Type its address, {s.slug}, to confirm.</Dialog.Description></Dialog.Header>
 <Input bind:value={confirmText} placeholder={s.slug} autocapitalize="none" aria-label="Address to confirm"/>
 <Button variant="destructive" disabled={confirmText!==s.slug||busy==='delete'} onclick={async()=>{busy='delete';try{const r=await api<Reply>(`/cloud/sites/${s.id}`,'DELETE');toast.success(r.message);removing=false;site=null;go('/cloud',true);await load()}catch(e){toast.error((e as Error).message)}finally{busy=''}}}>Delete for good</Button>
{/if}</Dialog.Content></Dialog.Root>
