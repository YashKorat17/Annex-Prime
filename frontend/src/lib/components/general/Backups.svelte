<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { DatabaseBackup, Download, Files, Upload, RotateCcw, Trash2, RefreshCw } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import RootUnlock from './RootUnlock.svelte';
 import Status from './Status.svelte';
 import TableMenu from './TableMenu.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { rootLocked, rootState } from '$lib/root';
 import { bytes, kinds, type Backup } from '$lib/types';
 import { takeFile } from '$lib/waiting.svelte';
 // Only the root account of AnnexOne (one per server, for good) reaches this page. A backup holds the whole database, every
 // company's, without the uploaded files, and goes to S3 when the server has its keys. Root also downloads the database and the
 // uploaded files, each as a zip of its own made on the spot, and uploads a downloaded one. Each backup in the list downloads,
 // restores or deletes. Company backups made before still show, and restore their one company.
 let {store}:{store:WorkspaceStore}=$props();
 let busy=$state(false);let loading=$state(true);let restoring=$state<Backup|null>(null);let confirm=$state('');let deleting=$state<Backup|null>(null);
 let picker=$state<HTMLInputElement>();let wanted=$state('');
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit'}).format(new Date(at));
 // Each kind of record is counted apart (customers, invoices…); backups listed from before that hold one records count.
 const counted=(b:Backup):Record<string,number>=>({...b.counts,records:[...kinds,'settlements','records'].reduce((n,k)=>n+(b.counts?.[k]??0),0)});
 const contents=(b:Backup)=>{const counts=counted(b);return [['companies','companies'],['records','records'],['files','files'],['images','images'],['users','accounts'],['audit','log entries']].filter(([k])=>counts[k]).map(([k,l])=>`${counts[k]} ${l}`).join(' · ')||'—'};
 const what=(b:Backup)=>b.part==='files'?'Uploaded files':b.whole?'Database':`One company${b.company?`: ${b.company}`:''} (older backup)`;
 let running=$derived(store.backups.some(b=>b.status==='running'));
 // The API opens backups only a while after root's password (428): the page asks for it again.
 let locked=$state(false);
 const failed=(e:unknown)=>{if(rootLocked(e))locked=true;else toast.error((e as Error).message)};
 const first=()=>{loading=true;store.loadBackups().catch(failed).finally(()=>loading=false)};
 onMount(first);
 // A running backup finishes in the background; check on it every few seconds.
 $effect(()=>{if(!running)return;const t=setInterval(()=>store.loadBackups().catch(()=>{}),3000);return()=>clearInterval(t)});
 // A zip asked for with Download database or Download uploaded files comes down by itself once it is ready.
 $effect(()=>{const b=wanted?store.backups.find(b=>b.id===wanted):null;if(!b||b.status==='running')return;wanted='';if(b.status==='ready')void download(b);else toast.error(b.error||'The zip could not be made.')});
 async function fetchZip(make:'database'|'files'){busy=true;try{const reply=await store.backupNow(make);wanted=reply.data.id;toast.success(make==='files'?'Packing the uploaded files. The download starts by itself.':'Packing the database. The download starts by itself.')}catch(e){failed(e)}finally{busy=false}}
 async function run(call:()=>Promise<{message:string}>){busy=true;try{toast.success((await call()).message);return true}catch(e){failed(e);return false}finally{busy=false}}
 // Right-click a backup (long-press on a phone): Download, Restore, Delete.
 // The browser takes the file by itself, so what the API would refuse is asked first.
 async function download(b:Backup){try{if(!(await rootState()).unlocked){locked=true;return}await takeFile(`/api/backups/${b.id}`,'Backup')}catch(e){failed(e)}}
 const menu=(b:Backup)=>[b.status==='ready'&&{label:'Download',icon:Download,run:()=>void download(b)},b.status==='ready'&&{label:'Restore',icon:RotateCcw,run:()=>{restoring=b;confirm=''}},b.status!=='running'&&{label:'Delete',icon:Trash2,danger:true,separator:true,run:()=>deleting=b}];
 async function refresh(){busy=true;try{await store.loadBackups()}catch(e){failed(e)}finally{busy=false}}
 async function upload(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];input.value='';if(!file)return;if(!file.name.toLowerCase().endsWith('.zip')){toast.error('Choose an AnnexOne backup .zip file.');return}await run(()=>store.uploadBackup(file))}
</script>
{#if locked}<RootUnlock what="A backup holds every company's data." onopen={()=>{locked=false;first()}}/>{:else}
<div class="grid gap-4">
 <section class="grid gap-4 rounded-lg border p-5 sm:grid-cols-[1fr_auto] sm:items-center">
  <div class="flex gap-3"><DatabaseBackup class="size-6 shrink-0"/><div><h2 class="font-semibold">Backups of the whole database</h2><p class="label mt-1 max-w-2xl text-sm">A backup is made automatically every day and the newest five are kept. It holds every collection of every database (including minute prices and the backups list), except device M-Pins, request logs, and account or company password and firm M-Pin hashes. Product images and files are not in it: download them on their own.</p>
   <p class="mt-2 text-sm">{#if store.backupBucket}Kept in S3, bucket <span class="font-medium" translate="no">{store.backupBucket}</span>{:else if !loading}Kept on this server. Add the AWS keys to the server's .env to keep them in S3.{/if}</p>
   <p class="label mt-1 max-w-2xl text-sm">Backups are packed hard to save space. To look into a downloaded one, use 7-Zip 24 or newer; to put it back, upload it here.</p>
   <p class="label mt-1 max-w-2xl text-sm">Uploaded files nobody opened for 3 months are packed into a zip on this server to save space. They still open as always; the first time takes a moment longer.</p></div></div>
  <div class="flex flex-wrap gap-2">
   <Button disabled={busy||running} onclick={()=>run(()=>store.backupNow())}><DatabaseBackup data-icon="inline-start"/>{running?'Backing up…':'Back up now'}</Button>
   <Button variant="outline" disabled={busy||running} onclick={()=>fetchZip('database')}><Download data-icon="inline-start"/>Download database</Button>
   <Button variant="outline" disabled={busy||running} onclick={()=>fetchZip('files')}><Files data-icon="inline-start"/>Download uploaded files</Button>
   <Button variant="outline" disabled={busy} onclick={refresh}><RefreshCw data-icon="inline-start"/>Refresh</Button>
   <input bind:this={picker} type="file" accept=".zip,application/zip" class="sr-only" aria-label="Upload a backup" onchange={upload} disabled={busy}/>
   <Button variant="outline" disabled={busy} onclick={()=>picker?.click()}><Upload data-icon="inline-start"/>Upload backup</Button>
  </div>
 </section>
 <TableMenu rows={store.backups} {menu} class="overflow-x-auto rounded-lg border px-2">
  {#if store.backups.length}<Table.Root class="data-table w-full"><thead><tr><th>Backup</th><th>Contains</th><th class="num">Size</th><th>Status</th><th class="text-right">Actions</th></tr></thead><tbody>
   {#each store.backups as b,i (b.id)}<tr data-menu={i}>
    <td class="whitespace-nowrap"><div class="font-medium">{when(b.createdAt)}</div><div class="label">{what(b)} · {b.auto?'automatic daily backup':b.createdByName}{b.s3?' · in S3':''}</div></td>
    <td class="text-xs">{contents(b)}{#if b.counts?.missingFiles}<div class="text-destructive">{b.counts.missingFiles} files were missing from storage</div>{/if}{#if b.error}<div class="text-destructive">{b.error}</div>{/if}</td>
    <td class="num">{b.size?bytes(b.size):'—'}</td>
    <td><Status value={b.status}/></td>
    <td><div class="flex justify-end gap-0.5">{#if b.status==='ready'}
     <Button variant="ghost" size="icon-sm" title="Download" aria-label="Download backup" onclick={()=>void download(b)}><Download/></Button>
     <Button variant="ghost" size="icon-sm" title="Restore" aria-label="Restore backup" onclick={()=>{restoring=b;confirm=''}}><RotateCcw/></Button>{/if}
     {#if b.status!=='running'}<Button variant="ghost" size="icon-sm" title="Delete" aria-label="Delete backup" onclick={()=>deleting=b}><Trash2/></Button>{/if}
    </div></td>
   </tr>{/each}
  </tbody></Table.Root>
  {:else}<p class="label px-4 py-10 text-center">{loading?'Loading backups…':'No backups yet. The first automatic backup runs within the hour, or back up the database now.'}</p>{/if}
 </TableMenu>
</div>{/if}
<Dialog.Root open={!!restoring} onOpenChange={o=>{if(!o)restoring=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Restore this backup?</Dialog.Title><Dialog.Description>{#if restoring?.part==='files'}Every uploaded file in the backup of {when(restoring.createdAt)} is written back. Files added since then stay, and no records change. A safety backup of the database is made first.{:else if restoring?.whole}The whole database, every company's records, accounts, links, orders, reports and activity log, goes back to the backup of {when(restoring.createdAt)}. Everything changed since then is lost, in every company. Accounts keep the passwords they have now; one the backup brings back that is no longer here signs in after a password reset. A safety backup of the whole database is made first, so you can undo this.{:else if restoring}The records, product images and files of {restoring.company||'its company'} go back to the backup of {when(restoring.createdAt)}. Changes made since then are lost from its lists. A safety backup of the whole database is made first, so you can undo this. Team accounts, business details and the activity log stay as they are.{/if}</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={async e=>{e.preventDefault();if(restoring&&await run(()=>store.restoreBackup(restoring!)))restoring=null}}><label class="grid gap-1.5"><span class="label">Type RESTORE to confirm</span><Input bind:value={confirm} required pattern="RESTORE" autocomplete="off"/></label><div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>restoring=null}>Cancel</Button><Button type="submit" variant="destructive" disabled={busy||confirm!=='RESTORE'}>{busy?'Restoring…':'Restore'}</Button></div></form>
</Dialog.Content></Dialog.Root>
<Dialog.Root open={!!deleting} onOpenChange={o=>{if(!o)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete this backup?</Dialog.Title><Dialog.Description>The backup file of {deleting?when(deleting.createdAt):''} is removed from {deleting?.s3?'S3':'this server'}. This cannot be undone.</Dialog.Description></Dialog.Header><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>deleting=null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={async()=>{if(deleting&&await run(()=>store.deleteBackup(deleting!)))deleting=null}}>Delete</Button></div></Dialog.Content></Dialog.Root>
