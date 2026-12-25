<script lang="ts">
 import { onDestroy, onMount, untrack } from 'svelte';
 import { Archive, ArchiveRestore, BadgeCheck, Bell, BellRing, Bug, Check, Clock, CreditCard, Ellipsis, FileText, Hammer, IndianRupee, Inbox, LifeBuoy, MessageSquare, ShieldAlert, ShoppingBag, UserCog, Wallet, Workflow } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as Sheet from '$lib/components/ui/sheet';
 import * as Tabs from '$lib/components/ui/tabs';
 import { desktop } from '$lib/desktop';
 import { go } from '$lib/router.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { hasFeature, noticeKind, type Notice, type NoticeKind } from '$lib/types';
 // The header's notifications: invoices from other companies on AnnexOne, companies a seller must confirm, orders from links, customer reports,
 // works past their due dates (workdue.rs) and the rest of the notice* kinds in mdl.rs. Each shows its kind, whom it is from and the code
 // it names, in a panel at the right (the whole screen on a phone); a kind filter narrows the list, and archiving moves one (or every read one) out of the inbox. New ones also show a message.
 let {store}:{store:WorkspaceStore}=$props();
 let open=$state(false);
 type Box='inbox'|'unread'|'archived';
 let box=$state<Box>('inbox');let kind=$state<NoticeKind|''>('');let busy=$state(false);let archLoading=$state(false);
 let unread=$derived(store.notices.filter(n=>!n.read).length);
 // Each kind's name, icon and colour, in the order the filter lists them.
 const noticeKinds:Record<NoticeKind,{label:string;icon:typeof Bell;tone:string}>={
  aes:{label:'AES',icon:FileText,tone:'bg-blue-50 text-blue-700'},
  match:{label:'GSTIN match',icon:BadgeCheck,tone:'bg-indigo-50 text-indigo-700'},
  process:{label:'Process',icon:Workflow,tone:'bg-violet-50 text-violet-700'},
  order:{label:'Order',icon:ShoppingBag,tone:'bg-emerald-50 text-emerald-700'},
  payment:{label:'Payment',icon:IndianRupee,tone:'bg-green-50 text-green-700'},
  comment:{label:'Comment',icon:MessageSquare,tone:'bg-sky-50 text-sky-700'},
  care:{label:'Customer care',icon:LifeBuoy,tone:'bg-orange-50 text-orange-700'},
  problem:{label:'Problem report',icon:Bug,tone:'bg-rose-50 text-rose-700'},
  due:{label:'Customer dues',icon:Clock,tone:'bg-amber-50 text-amber-800'},
  'work-due':{label:'Works due',icon:Hammer,tone:'bg-yellow-50 text-yellow-800'},
  reminder:{label:'Reminder',icon:Bell,tone:'bg-amber-50 text-amber-800'},
  security:{label:'Security',icon:ShieldAlert,tone:'bg-red-50 text-red-700'},
  plan:{label:'Plan',icon:CreditCard,tone:'bg-purple-50 text-purple-700'},
  account:{label:'Account',icon:UserCog,tone:'bg-slate-100 text-slate-700'},
  payout:{label:'Payout',icon:Wallet,tone:'bg-teal-50 text-teal-700'},
  other:{label:'Other',icon:Bell,tone:'bg-muted text-foreground'},
 };
 const kindOf=(n:Notice)=>noticeKinds[noticeKind(n)]??noticeKinds.other;
 let source=$derived(box==='archived'?store.archivedNotices:box==='unread'?store.notices.filter(n=>!n.read):store.notices);
 // The kinds in this box, with how many of each, for the filter.
 let kinds=$derived.by(()=>{const counts=new Map<NoticeKind,number>();for(const n of source){const k=noticeKind(n);counts.set(k,(counts.get(k)??0)+1)}
  return (Object.keys(noticeKinds) as NoticeKind[]).filter(k=>counts.has(k)).map(k=>({k,n:counts.get(k)!}))});
 let shown=$derived(kind?source.filter(n=>noticeKind(n)===kind):source);
 // Today, Yesterday, then the date, newest first as the API sends them.
 const dayKey=(at:string)=>new Date(at).toLocaleDateString('en-CA');
 const dayName=(key:string)=>{const d=new Date(),t=d.toLocaleDateString('en-CA');d.setDate(d.getDate()-1);
  return key===t?'Today':key===d.toLocaleDateString('en-CA')?'Yesterday':new Intl.DateTimeFormat('en-IN',{weekday:'short',day:'2-digit',month:'short',year:'numeric'}).format(new Date(key+'T00:00:00'))};
 let days=$derived.by(()=>{const out:{key:string;list:Notice[]}[]=[];for(const n of shown){const key=dayKey(n.at),last=out.at(-1);if(last?.key===key)last.list.push(n);else out.push({key,list:[n]})}return out});
 const clock=(at:string)=>{const mins=Math.floor((Date.now()-new Date(at).getTime())/60000);
  return mins<1?'Just now':mins<60?`${mins} min ago`:new Intl.DateTimeFormat('en-IN',{hour:'2-digit',minute:'2-digit'}).format(new Date(at))};
 // Undefined until the first check, so opening the app does not announce what already waited.
 let seen:string[]|undefined;
 let wave=$state(false);
 let waveTimer:ReturnType<typeof setTimeout>|null=null;
 let notifSupported=typeof window!=='undefined'&&'Notification' in window;
 let notifPerm=$state<NotificationPermission>(typeof window!=='undefined'&&'Notification' in window?Notification.permission:'denied');
 function triggerWave(){wave=true;if(waveTimer)clearTimeout(waveTimer);waveTimer=setTimeout(()=>{wave=false;waveTimer=null},15000)}
 async function requestDesktopPermission(){if(!notifSupported)return;try{notifPerm=await Notification.requestPermission()}catch{}}
 function sendDesktopNotifications(items:Notice[]){
  if(!items.length)return;
  const one=items[0];
  const title=items.length===1?`${kindOf(one).label} · AnnexOne`:`${items.length} new notifications · AnnexOne`;
  const body=items.length===1?one.text:items.slice(0,3).map(n=>`${kindOf(n).label}: ${n.text}`).join('\n');
  const tag=items.length===1?one.id:`batch-${one.id}`;
  if(desktop?.notify){desktop.notify(title,body,tag);return}
  if(!notifSupported||Notification.permission!=='granted')return;
  try{
   const n=new Notification(title,{body,tag:`annex-${tag}`});
   n.onclick=()=>{window.focus();open=false;if(items.length===1)go(one.link);else open=true};
  }catch{/* OS blocked notification */}
 }
 // A live update brings a notification at once (and read marks from other devices); the minute's check covers a stream that was down.
 async function check(){try{await store.loadNotices();const fresh=seen?store.notices.filter(n=>!n.read&&!seen!.includes(n.id)):[];seen=store.notices.map(n=>n.id);
  if(fresh.length){triggerWave();const one=fresh[0];toast.info(fresh.length===1?`${kindOf(one).label}: ${one.text}`:`${fresh.length} new notifications`,{action:{label:'Open',onClick:()=>open=true}});sendDesktopNotifications(fresh);if(hasFeature('aes'))await store.loadAes()}}catch{/* the next check catches up */}}
 function openInbox(){open=true;wave=false;if(notifSupported&&Notification.permission==='default')void requestDesktopPermission()}
 $effect(()=>{void store.changes.notices;void store.changes.all;untrack(()=>void check())});
 onMount(()=>{if(desktop&&notifSupported&&Notification.permission==='default')void requestDesktopPermission();const onVis=()=>{if(document.visibilityState==='visible')void check()};document.addEventListener('visibilitychange',onVis);const timer=setInterval(check,60000);return()=>{clearInterval(timer);document.removeEventListener('visibilitychange',onVis)}});
 onDestroy(()=>{if(waveTimer)clearTimeout(waveTimer)});
 // The archived tab loads when it opens, and again on each live change while it is open.
 $effect(()=>{if(open&&box==='archived'){void store.changes.notices;untrack(()=>{archLoading=true;void store.loadArchivedNotices().catch(e=>toast.error((e as Error).message)).finally(()=>archLoading=false)})}});
 $effect(()=>{void box;untrack(()=>{if(kind&&!kinds.some(x=>x.k===kind))kind=''})});
 async function follow(n:Notice){open=false;go(n.link);if(!n.read)await store.readNotices(n.id).catch(e=>toast.error((e as Error).message))}
 async function run(job:()=>Promise<unknown>){if(busy)return;busy=true;try{await job()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 const archive=(n:Notice,archived:boolean)=>run(async()=>{const r=await store.archiveNotices([n.id],archived);toast.success(r.message)});
 // The kind's notifications shown here (the read ones, in the inbox): never an empty list, which would archive every read one.
 const archiveShown=()=>run(async()=>{const ids=shown.filter(n=>n.read||box!=='inbox').map(n=>n.id).slice(0,100);if(!ids.length){toast.info('None of these are read yet');return}
  const r=await store.archiveNotices(ids);toast.success(r.message)});
 const archiveRead=()=>run(async()=>{const r=await store.archiveNotices([]);toast.success(r.message)});
 const boxes:[Box,string][]=[['inbox','Inbox'],['unread','Unread'],['archived','Archived']];
</script>
<Button variant="outline" size="icon" class="relative overflow-visible" aria-label={unread?`${unread} unread notifications`:'Notifications'} title="Notifications" onclick={openInbox}>
 {#if wave}
  <span class="pointer-events-none absolute -inset-1 rounded-lg bg-amber-400/30 animate-ping" aria-hidden="true"></span>
  <span class="pointer-events-none absolute -inset-2 rounded-xl ring-2 ring-amber-500/60 animate-ping [animation-delay:280ms]" aria-hidden="true"></span>
 {:else if unread}
  <span class="pointer-events-none absolute -inset-0.5 rounded-md ring-2 ring-destructive/45 animate-ping" aria-hidden="true"></span>
 {/if}
 {#if unread||wave}<BellRing class={wave?'animate-bounce':''}/>{:else}<Inbox/>{/if}
 {#if unread}<span class="bg-destructive absolute -top-1.5 -right-1.5 rounded-full px-1.5 text-xs font-semibold text-white tabular-nums">{unread}</span>{/if}
</Button>
<Sheet.Root bind:open><Sheet.Content side="right" class="gap-0 p-0 data-[side=right]:w-full data-[side=right]:sm:max-w-md">
 <Sheet.Header class="gap-3 border-b p-4 pb-3">
  <div class="flex items-center gap-2 pr-9">
   <Sheet.Title class="text-lg font-semibold">Notifications</Sheet.Title>
   {#if unread}<span class="bg-destructive rounded-full px-2 py-0.5 text-xs font-semibold text-white tabular-nums">{unread} new</span>{/if}
   {#if box!=='archived'&&store.notices.length}<DropdownMenu.Root><DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} variant="ghost" size="icon-sm" class="ml-auto" disabled={busy} aria-label="More for notifications" title="More"><Ellipsis/></Button>{/snippet}</DropdownMenu.Trigger>
    <DropdownMenu.Content align="end" class="w-56">
     <DropdownMenu.Item class="justify-start" disabled={!unread} onSelect={()=>run(()=>store.readNotices())}><Check/>Mark all read</DropdownMenu.Item>
     <DropdownMenu.Item class="justify-start" disabled={!store.notices.some(n=>n.read)} onSelect={archiveRead}><Archive/>Archive every read one</DropdownMenu.Item>
     {#if kind}<DropdownMenu.Separator/><DropdownMenu.Item class="justify-start" disabled={!shown.length} onSelect={archiveShown}><Archive/>Archive {box==='inbox'?'read ':''}{noticeKinds[kind].label.toLowerCase()} notifications</DropdownMenu.Item>{/if}
    </DropdownMenu.Content></DropdownMenu.Root>{/if}
  </div>
  <Sheet.Description class="sr-only">What came in for this company: reminders due, invoices from other businesses, orders and payments on your links, reports, dues and works past their dates.</Sheet.Description>
  <Tabs.Root value={box} onValueChange={v=>box=v as Box}><Tabs.List class="grid w-full grid-cols-3" aria-label="Notifications">{#each boxes as [v,text] (v)}<Tabs.Trigger value={v}>{text}{#if v==='unread'&&unread} <span class="tabular-nums">({unread})</span>{/if}</Tabs.Trigger>{/each}</Tabs.List></Tabs.Root>
  {#if kinds.length>1}<div class="no-scrollbar -mx-4 flex gap-1.5 overflow-x-auto px-4" role="group" aria-label="Kind">
   {#each [{k:'' as const,n:source.length},...kinds] as {k,n} (k)}{const K=$derived(k?noticeKinds[k]:null)}<button type="button" aria-pressed={kind===k} onclick={()=>kind=kind===k?'':k} class={['flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-xs font-medium transition-colors',kind===k?'bg-foreground text-background border-foreground':'hover:bg-muted']}>{#if K}<K.icon class="size-3"/>{/if}{K?.label??'All'}<span class="tabular-nums opacity-60">{n}</span></button>{/each}
  </div>{/if}
 </Sheet.Header>
 {#if notifSupported&&!desktop?.notify&&notifPerm==='default'}<div class="bg-muted/50 flex items-center gap-3 border-b px-4 py-2.5 text-xs"><BellRing class="size-4 shrink-0"/><span class="min-w-0 flex-1">See new ones on this device even when AnnexOne is behind another window.</span><Button type="button" size="sm" variant="outline" class="h-7 shrink-0 text-xs" onclick={requestDesktopPermission}>Turn on</Button></div>{/if}
 <div class="min-h-0 flex-1 overflow-y-auto overscroll-contain pb-6">
  {#each days as d (d.key)}<div class="bg-popover/95 text-muted-foreground sticky top-0 z-10 flex justify-between px-4 pt-3 pb-1.5 text-xs font-medium backdrop-blur"><span>{dayName(d.key)}</span><span class="tabular-nums">{d.list.length}</span></div>
   <ul class="divide-y">{#each d.list as n (n.id)}{const K=$derived(kindOf(n))}<li class={['group hover:bg-muted/50 relative flex items-start gap-3 px-4 py-3 transition-colors',!n.read&&'bg-blue-50/60']}>
    {#if !n.read}<span class="absolute inset-y-0 left-0 w-0.5 bg-blue-600" aria-hidden="true"></span>{/if}
    <span class={['flex size-9 shrink-0 items-center justify-center rounded-lg',K.tone]}><K.icon class="size-4.5"/></span>
    <button type="button" class="min-w-0 flex-1 cursor-pointer text-left" onclick={()=>follow(n)}>
     <span class={['block text-sm leading-snug break-words',!n.read&&'font-semibold']}>{n.text}</span>
     <span class="text-muted-foreground mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-xs"><span>{K.label}</span>{#if n.from}<span aria-hidden="true">·</span><span class="max-w-40 truncate" translate="no">{n.from}</span>{/if}{#if n.ref}<span class="bg-muted text-foreground rounded px-1.5 font-mono text-[11px]" translate="no">{n.ref}</span>{/if}<span aria-hidden="true">·</span><span class="shrink-0">{clock(n.at)}</span>{#if !n.read}<span class="sr-only">Unread</span>{/if}</span>
    </button>
    <div class="flex shrink-0 gap-0.5 transition-opacity focus-within:opacity-100 pointer-fine:opacity-0 pointer-fine:group-hover:opacity-100 pointer-fine:focus-within:opacity-100">
     {#if box==='archived'}<Button variant="ghost" size="icon" class="size-7" disabled={busy} title="Move back to the inbox" aria-label="Move back to the inbox" onclick={()=>archive(n,false)}><ArchiveRestore class="size-4"/></Button>
     {:else}{#if !n.read}<Button variant="ghost" size="icon" class="size-7" disabled={busy} title="Mark read" aria-label="Mark read" onclick={()=>run(()=>store.readNotices(n.id))}><Check class="size-4"/></Button>{/if}<Button variant="ghost" size="icon" class="size-7" disabled={busy} title="Archive" aria-label="Archive" onclick={()=>archive(n,true)}><Archive class="size-4"/></Button>{/if}
    </div>
   </li>{/each}</ul>
  {:else}<div class="text-muted-foreground flex flex-col items-center gap-3 px-6 py-20 text-center text-sm"><span class="bg-muted flex size-12 items-center justify-center rounded-full">{#if box==='archived'}<Archive class="size-5"/>{:else}<Inbox class="size-5"/>{/if}</span>{box==='archived'?(archLoading?'Loading…':'Nothing archived.'):box==='unread'?'All read.':'Nothing yet.'}</div>{/each}
 </div>
</Sheet.Content></Sheet.Root>
