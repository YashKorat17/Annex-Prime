<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Check, ChevronDown, CircleCheck, CircleX, DatabaseBackup, Download, Files, Play, Upload, RotateCcw, ServerCog, Trash2, RefreshCw, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Alert from '$lib/components/ui/alert';
 import { Button } from '$lib/components/ui/button';
 import * as Collapsible from '$lib/components/ui/collapsible';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Progress } from '$lib/components/ui/progress';
 import { Spinner } from '$lib/components/ui/spinner';
 import RootUnlock from './RootUnlock.svelte';
 import Status from './Status.svelte';
 import TableMenu from './TableMenu.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { restore, uploads, type Restoring } from '$lib/backups.svelte';
 import { rootLocked, rootState } from '$lib/root';
 import { bytes, kinds, type Backup } from '$lib/types';
 import { takeFile } from '$lib/waiting.svelte';
 // Only the root account of AnnexOne (one per server, for good) reaches this page. A backup holds the whole database, every
 // company's, without the uploaded files, and goes to S3 when the server has its keys. Root also downloads the database and the
 // uploaded files, each as a zip of its own made on the spot, and uploads both to another server, where one restore puts them back
 // together: that is how AnnexOne moves. Each backup in the list downloads,
 // restores or deletes. Company backups made before still show, and restore their one company.
 let {store}:{store:WorkspaceStore}=$props();
 let busy=$state(false);let loading=$state(true);let restoring=$state<Backup[]>([]);let confirm=$state('');let deleting=$state<Backup|null>(null);
 let wanted=$state('');let steps=$state(false);
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit'}).format(new Date(at));
 // An uploaded zip is of the day it was made, not of the day it came here.
 const made=(b?:Backup)=>b?when(b.madeAt??b.createdAt):'';
 // Each kind of record is counted apart (customers, invoices…); backups listed from before that hold one records count.
 const counted=(b:Backup):Record<string,number>=>({...b.counts,records:[...kinds,'settlements','records'].reduce((n,k)=>n+(b.counts?.[k]??0),0)});
 const contents=(b:Backup)=>{const counts=counted(b);return [['companies','companies'],['records','records'],...(b.part==='files'?[['uploads','uploaded files'],['downloads','desktop apps']]:[['files','files'],['images','images']]),['users','accounts'],['audit','log entries']].filter(([k])=>counts[k]).map(([k,l])=>`${counts[k]} ${l}`).join(' · ')||'—'};
 const what=(b:Backup)=>b.part==='files'?'Uploaded files and desktop apps':b.whole?'Database':`One company${b.company?`: ${b.company}`:''} (older backup)`;
 let running=$derived(store.backups.some(b=>b.status==='running'));
 // The two zips that move AnnexOne, each with the newest one uploaded here. Once that one was put back none is offered, an older one
 // neither: after the move a second go would throw away what was done since. The list below still has them.
 const parts=[
  {key:'database',title:'Database',about:'Every company\'s records, accounts, links, orders and activity log.',icon:DatabaseBackup,down:'Download database',up:'Upload database'},
  {key:'files',title:'Files',about:'Photos, documents and CAD files, and every AnnexOne Desktop app on the Downloads page.',icon:Files,down:'Download files',up:'Upload files'},
 ] as const;
 const newest=(key:'database'|'files')=>{const b=store.backups.find(b=>b.whole&&b.status==='ready'&&!!b.madeAt&&(b.part==='files')===(key==='files'));return b?.backAt?undefined:b};
 let here=$derived({database:newest('database'),files:newest('files')});
 let both=$derived([here.database,here.files].filter(b=>!!b));
 let sending=$derived(uploads.database.going||uploads.files.going);
 // The API opens backups only a while after root's password (428): the page asks for it again.
 let locked=$state(false);
 const failed=(e:unknown)=>{if(rootLocked(e))locked=true;else toast.error((e as Error).message)};
 // A restore begun in another tab, or before this page was opened anew, is followed here too.
 const load=async()=>{const r=await store.loadBackups();if(r&&!restore.now)void follow(r)};
 const first=()=>{loading=true;load().catch(failed).finally(()=>loading=false)};
 onMount(first);
 // A running backup finishes in the background; check on it every few seconds.
 $effect(()=>{if(!running||restore.now)return;const t=setInterval(()=>load().catch(()=>{}),3000);return()=>clearInterval(t)});
 // A zip asked for with Download database or Download files comes down by itself once it is ready.
 $effect(()=>{const b=wanted?store.backups.find(b=>b.id===wanted):null;if(!b||b.status==='running')return;wanted='';if(b.status==='ready')void download(b);else toast.error(b.error||'The zip could not be made.')});
 // An upload that waited for root's password goes on once it is given.
 $effect(()=>{if(uploads.database.locked||uploads.files.locked)locked=true});
 function opened(){locked=false;first();for(const {key} of parts)if(uploads[key].locked)void send(key)}
 async function fetchZip(make:'database'|'files'){busy=true;try{const reply=await store.backupNow(make);wanted=reply.data.id;toast.success(make==='files'?'Packing the files and desktop apps. The download starts by itself.':'Packing the database. The download starts by itself.')}catch(e){failed(e)}finally{busy=false}}
 async function run(call:()=>Promise<{message:string}>){busy=true;try{toast.success((await call()).message);return true}catch(e){failed(e);return false}finally{busy=false}}
 // Right-click a backup (long-press on a phone): Download, Restore, Delete.
 // The browser takes the file by itself, so what the API would refuse is asked first.
 async function download(b:Backup){try{if(!(await rootState()).unlocked){locked=true;return}await takeFile(`/api/backups/${b.id}`,'Backup')}catch(e){failed(e)}}
 const ask=(...list:Backup[])=>{restoring=list;confirm=''};
 const menu=(b:Backup)=>[b.status==='ready'&&{label:'Download',icon:Download,run:()=>void download(b)},b.status==='ready'&&{label:'Restore',icon:RotateCcw,run:()=>ask(b)},b.status!=='running'&&{label:'Delete',icon:Trash2,danger:true,separator:true,run:()=>deleting=b}];
 async function refresh(){busy=true;try{await load()}catch(e){failed(e)}finally{busy=false}}
 function choose(e:Event,key:'database'|'files'){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];input.value='';if(!file)return;if(!file.name.toLowerCase().endsWith('.zip')){toast.error('Choose an AnnexOne backup .zip file.');return}void send(key,file)}
 async function send(key:'database'|'files',file?:File){
  const b=await uploads[key].send(file);if(!b)return;
  // The zip says what it is, whichever button it came by.
  const is=b.part==='files'?'files':'database';
  toast.success(!b.whole?'Backup uploaded. You can restore it from the list.':is===key?`${parts.find(p=>p.key===key)!.title} uploaded`:is==='files'?'This zip holds the files, so it is kept as the files':'This zip holds the database, so it is kept as the database');
  await load().catch(failed);
 }
 // The records went back too: what the page holds is of before, so it opens again.
 async function follow(r:Restoring){if(!await restore.follow(r))return;if(restore.end?.well&&restore.end.database)restore.reload();else await load().catch(()=>{})}
 async function begin(){const [a,b]=restoring;busy=true;try{const r=await restore.start(a,b);restoring=[];void follow(r)}catch(e){failed(e)}finally{busy=false}}
 // What a restore does, one after another; the page shows those that are part of this one.
 const doing:Record<string,string>={fetch:'Fetching the backup',check:'Checking the backup',safety:'Saving the database as it is now',files:'Putting back the files and desktop apps',database:'Putting back the database',settle:'Getting everything ready'};
 const share=(r:Restoring)=>r.all?Math.min(100,Math.floor(r.done*100/r.all)):0;
 const speed=(u:typeof uploads.files)=>{const s=(performance.now()-u.since)/1000,gone=u.loaded-u.from;if(s<2||gone<=0||!u.file)return '';const left=Math.round((u.file.size-u.loaded)/(gone/s));return ` · ${bytes(Math.round(gone/s))}/s · ${left<60?`${left} s`:`${Math.ceil(left/60)} min`} left`};
</script>
{#if restore.now}{const r=$derived(restore.now)}<section class="mb-4 grid gap-3 rounded-lg border p-5" role="status">
 <div class="flex items-center gap-3"><Spinner class="size-5"/><h2 class="font-semibold">{doing[r.step]??doing.settle}</h2>{#if r.all}<span class="label ml-auto tabular-nums">{bytes(Math.min(r.done,r.all))} / {bytes(r.all)} · {share(r)}%</span>{/if}</div>
 {#if r.all}<Progress value={share(r)}/>{/if}
 <p class="label text-sm">{restore.away?'The server does not answer; trying again.':r.database?'It goes on by itself, even when this page is closed. AnnexOne is closed for everybody while the database goes back.':'It goes on by itself, even when this page is closed.'}</p>
</section>{/if}
{#if restore.end&&!restore.now}<Alert.Root class="mb-4" variant={restore.end.well?'default':'destructive'}>{#if restore.end.well}<CircleCheck/>{:else}<CircleX/>{/if}<Alert.Title>{restore.end.well?'Restored':'Not restored'}</Alert.Title><Alert.Description>{restore.end.message}{#if restore.end.well&&restore.end.database}{' '}Accounts that were not on this server have no password yet: Forgot password on the sign-in page emails them a code.{/if}</Alert.Description><Alert.Action><Button size="icon-sm" variant="ghost" aria-label="Close" onclick={()=>restore.end=null}><X/></Button></Alert.Action></Alert.Root>{/if}
{#if locked}<RootUnlock what="A backup holds every company's data." onopen={opened}/>{:else}
<div class="grid gap-4">
 <section class="grid gap-4 rounded-lg border p-5">
  <div class="flex gap-3"><ServerCog class="size-6 shrink-0"/><div><h2 class="font-semibold">Move to another server</h2><p class="label mt-1 max-w-3xl text-sm">Two zips hold all of AnnexOne: the database and the files. Download both on the old server, upload both on the new one, and restore them in one go.</p></div></div>
  <div class="grid gap-3 md:grid-cols-2">
   {#each parts as p (p.key)}{const u=$derived(uploads[p.key])}{const b=$derived(here[p.key])}<div class="grid content-start gap-3 rounded-lg border p-4">
    <div class="flex gap-2.5"><p.icon class="mt-0.5 size-5 shrink-0"/><div class="min-w-0"><h3 class="font-medium">{p.title}</h3><p class="label text-sm">{p.about}</p></div></div>
    <div class="flex flex-wrap gap-2">
     <Button variant="outline" disabled={busy||running||!!restore.now} onclick={()=>fetchZip(p.key)}><Download data-icon="inline-start"/>{p.down}</Button>
     <Button variant="outline" disabled={!!u.file||!!restore.now} onclick={e=>(e.currentTarget.nextElementSibling as HTMLInputElement).click()}><Upload data-icon="inline-start"/>{p.up}</Button>
     <input type="file" accept=".zip,application/zip" class="hidden" tabindex="-1" aria-label={p.up} onchange={e=>choose(e,p.key)}/>
    </div>
    {#if u.file}{const gone=$derived(Math.min(99,Math.floor(u.loaded*100/u.file.size)))}<div class="grid gap-1.5" role="status">
     <div class="flex items-center gap-2 text-sm"><span class="min-w-0 flex-1 truncate font-medium" translate="no">{u.file.name}</span>{#if !u.going}<Button size="sm" variant="outline" onclick={()=>void send(p.key)}><Play data-icon="inline-start"/>Go on</Button>{/if}<Button size="icon-sm" variant="ghost" title="Stop" aria-label="Stop the upload" onclick={()=>u.stop()}><X/></Button></div>
     <Progress value={gone}/>
     <p class="label text-xs tabular-nums">{bytes(u.loaded)} / {bytes(u.file.size)} · {gone}%{u.going?speed(u):''}</p>
     {#if u.error}<p class="text-destructive text-sm">{u.error}</p>{/if}
    </div>{:else if b}<p class="flex gap-2 text-sm"><Check class="mt-0.5 size-4 shrink-0 text-emerald-700"/><span>Uploaded: the backup of {made(b)} · {contents(b)} · {bytes(b.size)}</span></p>{/if}
   </div>{/each}
  </div>
  {#if both.length}<div class="flex flex-wrap items-center gap-x-4 gap-y-2"><Button disabled={busy||sending||running||!!restore.now} onclick={()=>ask(...both)}><RotateCcw data-icon="inline-start"/>{both.length===2?'Restore both':here.files?'Restore files':'Restore database'}</Button><p class="label min-w-0 flex-1 basis-60 text-sm">{both.length===2?'Both uploads go back together: the files first, then the database.':here.files?'Upload the database too, and both go back together.':'Upload the files too, and both go back together.'}</p></div>{/if}
  <Collapsible.Root bind:open={steps}><Collapsible.Trigger type="button" class="label inline-flex cursor-pointer items-center gap-1 text-sm hover:text-foreground"><ChevronDown class="size-4 transition-transform {steps?'rotate-180':''}"/>How to move, step by step</Collapsible.Trigger>
   <Collapsible.Content><ol class="mt-3 grid max-w-3xl list-decimal gap-2 pl-5 text-sm">
    <li>On this server: press Download database, then Download files. Keep both zips on your computer. What anybody saves here afterwards does not move.</li>
    <li>On the new server: copy the AnnexOne folder with its .env file, start it, and point your domain to it.</li>
    <li>Open the master console there. A server with no data opens for the email in ROOT_EMAIL of its .env: enter it, choose a password, and type the code from your email.</li>
    <li>Under Backups there: upload the database and the files, then press Restore both. Your own account comes back with everything else, with the password you just chose.</li>
    <li>Look around on the new server. When all is there, stop AnnexOne on this one, and delete the two uploaded zips from the list there to free their space.</li>
   </ol><p class="label mt-3 max-w-3xl text-sm">Passwords and M-Pins are never in a backup: after the move everybody else presses Forgot password once, and computers with AnnexOne Desktop sign in again.</p></Collapsible.Content></Collapsible.Root>
 </section>
 <section class="grid gap-4 rounded-lg border p-5 sm:grid-cols-[1fr_auto] sm:items-center">
  <div class="flex gap-3"><DatabaseBackup class="size-6 shrink-0"/><div><h2 class="font-semibold">Backups of the whole database</h2><p class="label mt-1 max-w-2xl text-sm">A backup is made automatically every day and the newest five are kept. It holds every collection of every database (including minute prices and the backups list), except device M-Pins, request logs, and account or company password and firm M-Pin hashes. Product images and files are not in it: download them on their own.</p>
   <p class="mt-2 text-sm">{#if store.backupBucket}Kept in S3, bucket <span class="font-medium" translate="no">{store.backupBucket}</span>{:else if !loading}Kept on this server. Add the AWS keys to the server's .env to keep them in S3.{/if}</p>
   <p class="label mt-1 max-w-2xl text-sm">Backups are packed hard to save space. To look into a downloaded one, use 7-Zip 24 or newer; to put it back, upload it here.</p>
   <p class="label mt-1 max-w-2xl text-sm">Uploaded files nobody opened for 3 months are packed into a zip on this server to save space. They still open as always; the first time takes a moment longer.</p></div></div>
  <div class="flex flex-wrap gap-2">
   <Button disabled={busy||running||!!restore.now} onclick={()=>run(()=>store.backupNow())}><DatabaseBackup data-icon="inline-start"/>{running?'Backing up…':'Back up now'}</Button>
   <Button variant="outline" disabled={busy} onclick={refresh}><RefreshCw data-icon="inline-start"/>Refresh</Button>
  </div>
 </section>
 {#snippet about(b:Backup)}<div class="font-medium">{made(b)}</div><div class="label">{what(b)} · {b.auto?'automatic daily backup':b.createdByName}{b.s3?' · in S3':''}</div>{#if b.backAt}<div class="label">Restored {when(b.backAt)}</div>{/if}{/snippet}
 {#snippet holds(b:Backup)}{contents(b)}{#if b.counts?.missingFiles}<div class="text-destructive">{b.counts.missingFiles} files were missing from storage</div>{/if}{#if b.error}<div class="text-destructive">{b.error}</div>{/if}{/snippet}
 {#snippet actions(b:Backup)}<div class="flex justify-end gap-0.5">{#if b.status==='ready'}
  <Button variant="ghost" size="icon-sm" title="Download" aria-label="Download backup" onclick={()=>void download(b)}><Download/></Button>
  <Button variant="ghost" size="icon-sm" title="Restore" aria-label="Restore backup" disabled={!!restore.now} onclick={()=>ask(b)}><RotateCcw/></Button>{/if}
  {#if b.status!=='running'}<Button variant="ghost" size="icon-sm" title="Delete" aria-label="Delete backup" onclick={()=>deleting=b}><Trash2/></Button>{/if}
 </div>{/snippet}
 <TableMenu rows={store.backups} {menu} class="overflow-x-auto rounded-lg border px-2">
  {#if store.backups.length}<div class="hidden md:block"><Table.Root class="data-table w-full"><thead><tr><th>Backup</th><th>Contains</th><th class="num">Size</th><th>Status</th><th class="text-right">Actions</th></tr></thead><tbody>
   {#each store.backups as b,i (b.id)}<tr data-menu={i}>
    <td class="whitespace-nowrap">{@render about(b)}</td>
    <td class="text-xs">{@render holds(b)}</td>
    <td class="num">{b.size?bytes(b.size):'—'}</td>
    <td><Status value={b.status}/></td>
    <td>{@render actions(b)}</td>
   </tr>{/each}
  </tbody></Table.Root></div>
  <!-- A phone has no room for the columns: the buttons would stand past its edge. -->
  <ul class="divide-y md:hidden">{#each store.backups as b,i (b.id)}<li data-menu={i} class="grid gap-1.5 px-1 py-3 text-sm">
   <div class="flex items-start justify-between gap-2"><div class="min-w-0">{@render about(b)}</div><Status value={b.status}/></div>
   <div class="text-xs">{@render holds(b)}</div>
   <div class="flex items-center justify-between gap-2"><span class="label tabular-nums">{b.size?bytes(b.size):''}</span>{@render actions(b)}</div>
  </li>{/each}</ul>
  {:else}<p class="label px-4 py-10 text-center">{loading?'Loading backups…':'No backups yet. The first automatic backup runs within the hour, or back up the database now.'}</p>{/if}
 </TableMenu>
</div>{/if}
<Dialog.Root open={restoring.length>0} onOpenChange={o=>{if(!o)restoring=[]}}>{const files=$derived(restoring.find(b=>b.part==='files'))}{const data=$derived(restoring.find(b=>b.part!=='files'))}<Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>{restoring.length===2?'Restore both?':'Restore this backup?'}</Dialog.Title><Dialog.Description>{#if files}Every uploaded file and desktop app in the backup of {made(files)} is written back. Files added since then stay{data?'.':', and no records change. A safety backup of the database is made first.'}{/if} {#if data?.whole}The whole database, every company's records, accounts, links, orders, reports and activity log, goes back to the backup of {made(data)}. Everything changed since then is lost, in every company. Accounts keep the passwords they have now; one the backup brings back that is no longer here signs in after a password reset. A safety backup of the whole database is made first, so you can undo this.{:else if data}The records, product images and files of {data.company||'its company'} go back to the backup of {made(data)}. Changes made since then are lost from its lists. A safety backup of the whole database is made first, so you can undo this. Team accounts, business details and the activity log stay as they are.{/if}</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={e=>{e.preventDefault();void begin()}}><label class="grid gap-1.5"><span class="label">Type RESTORE to confirm</span><Input bind:value={confirm} required pattern="RESTORE" autocomplete="off"/></label><div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>restoring=[]}>Cancel</Button><Button type="submit" variant="destructive" disabled={busy||confirm!=='RESTORE'}>{busy?'Restoring…':'Restore'}</Button></div></form>
</Dialog.Content></Dialog.Root>
<Dialog.Root open={!!deleting} onOpenChange={o=>{if(!o)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete this backup?</Dialog.Title><Dialog.Description>The backup file of {deleting?made(deleting):''} is removed from {deleting?.s3?'S3':'this server'}. This cannot be undone.</Dialog.Description></Dialog.Header><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>deleting=null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={async()=>{if(deleting&&await run(()=>store.deleteBackup(deleting!)))deleting=null}}>Delete</Button></div></Dialog.Content></Dialog.Root>
