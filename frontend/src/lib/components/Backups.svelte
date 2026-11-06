<script lang="ts">
 import { onMount } from 'svelte';
 import { DatabaseBackup, Download, Upload, RotateCcw, Trash2, RefreshCw } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import Status from './Status.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { bytes, kinds, type Backup } from '$lib/types';
 // Only the root account of AnnexPrime (one per server, for good) reaches this page.
 let {store}:{store:WorkspaceStore}=$props();
 let busy=$state(false);let loading=$state(true);let restoring=$state<Backup|null>(null);let confirm=$state('');let deleting=$state<Backup|null>(null);
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit'}).format(new Date(at));
 // Each kind of record is counted apart (customers, invoices…); backups listed from before that hold one records count.
 const counted=(b:Backup):Record<string,number>=>({...b.counts,records:[...kinds,'settlements','records'].reduce((n,k)=>n+(b.counts?.[k]??0),0)});
 const contents=(b:Backup)=>{const counts=counted(b);return [['records','records'],['files','files'],['images','images'],['users','team members'],['audit','log entries']].filter(([k])=>counts[k]).map(([k,l])=>`${counts[k]} ${l}`).join(' · ')||'—'};
 let running=$derived(store.backups.some(b=>b.status==='running'));
 onMount(()=>{store.loadBackups().catch(e=>toast.error((e as Error).message)).finally(()=>loading=false)});
 // A running backup finishes in the background; check on it every few seconds.
 $effect(()=>{if(!running)return;const t=setInterval(()=>store.loadBackups().catch(()=>{}),3000);return()=>clearInterval(t)});
 async function run(call:()=>Promise<{message:string}>){busy=true;try{toast.success((await call()).message);return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 // The main account of the whole server downloads the entire database (every company) after a code emailed to it.
 let dump=$state({sent:false,code:''});
 async function dumpStep(e:SubmitEvent){e.preventDefault();if(!dump.sent){if(await run(()=>store.dumpCode()))dump.sent=true;return}
  let url='';if(await run(async()=>{const r=await store.dumpTicket(dump.code);url=r.data.url;return r})){dump={sent:false,code:''};location.assign(url)}}
 async function upload(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];input.value='';if(!file)return;if(!file.name.toLowerCase().endsWith('.zip')){toast.error('Choose an AnnexPrime backup .zip file.');return}await run(()=>store.uploadBackup(file))}
</script>
<div class="grid gap-4">
 {#if store.root}<form class="grid gap-3 rounded-lg border p-5 sm:grid-cols-[1fr_auto] sm:items-end" onsubmit={dumpStep}>
  <div class="flex gap-3"><DatabaseBackup class="size-6 shrink-0"/><div><h2 class="font-semibold">Whole database</h2><p class="label mt-1 max-w-2xl text-sm">As the root account of AnnexPrime you can download every collection of the database, every company's, as one .zip of JSON lines. Uploaded files stay on the server and are not in it. A code is emailed to {store.user?.email} first.</p>
   {#if dump.sent}<label class="mt-3 grid max-w-xs gap-1.5"><span class="label">The 6-digit code</span><Input bind:value={dump.code} required inputmode="numeric" pattern={"[0-9]{6}"} maxlength={6} autocomplete="one-time-code"/></label>{/if}</div></div>
  <Button type="submit" disabled={busy}><Download data-icon="inline-start"/>{dump.sent?'Download database':'Email me a code'}</Button>
 </form>{/if}
 <section class="grid gap-4 rounded-lg border p-5 sm:grid-cols-[1fr_auto] sm:items-center">
  <div class="flex gap-3"><DatabaseBackup class="size-6 shrink-0"/><div><h2 class="font-semibold">Backups of all data and files</h2><p class="label mt-1 max-w-2xl text-sm">Each backup is one .zip with every record, product image, uploaded file, team account and the activity log of {store.company.name}. A backup is made automatically every day and the newest seven are kept. Download backups to keep a copy away from this computer.</p></div></div>
  <div class="flex flex-wrap gap-2">
   <Button disabled={busy||running} onclick={()=>run(()=>store.backupNow())}><DatabaseBackup data-icon="inline-start"/>{running?'Backing up…':'Back up now'}</Button>
   <Button variant="outline" disabled={busy} onclick={()=>store.loadBackups()} aria-label="Refresh"><RefreshCw/></Button>
   <label class="inline-flex"><span class="sr-only">Upload a backup</span><input type="file" accept=".zip,application/zip" class="sr-only" onchange={upload} disabled={busy}/><Button variant="outline" disabled={busy} onclick={e=>(e.currentTarget.parentElement?.querySelector('input') as HTMLInputElement).click()}><Upload data-icon="inline-start"/>Upload backup</Button></label>
  </div>
 </section>
 <div class="overflow-x-auto rounded-lg border px-2">
  {#if store.backups.length}<table class="data-table w-full"><thead><tr><th>Backup</th><th>Contains</th><th class="num">Size</th><th>Status</th><th class="text-right">Actions</th></tr></thead><tbody>
   {#each store.backups as b (b.id)}<tr>
    <td class="whitespace-nowrap"><div class="font-medium">{when(b.createdAt)}</div><div class="label">{b.auto?'Automatic daily backup':b.createdByName}</div></td>
    <td class="text-xs">{contents(b)}{#if b.counts?.missingFiles}<div class="text-destructive">{b.counts.missingFiles} files were missing from storage</div>{/if}{#if b.error}<div class="text-destructive">{b.error}</div>{/if}</td>
    <td class="num">{b.size?bytes(b.size):'—'}</td>
    <td><Status value={b.status}/></td>
    <td><div class="flex justify-end gap-0.5">{#if b.status==='ready'}
     <Button variant="ghost" size="icon-sm" title="Download" aria-label="Download backup" href={`/api/backups/${b.id}`} download><Download/></Button>
     <Button variant="ghost" size="icon-sm" title="Restore" aria-label="Restore backup" onclick={()=>{restoring=b;confirm=''}}><RotateCcw/></Button>{/if}
     {#if b.status!=='running'}<Button variant="ghost" size="icon-sm" title="Delete" aria-label="Delete backup" onclick={()=>deleting=b}><Trash2/></Button>{/if}
    </div></td>
   </tr>{/each}
  </tbody></table>
  {:else}<p class="label px-4 py-10 text-center">{loading?'Loading backups…':'No backups yet. The first automatic backup runs within the hour.'}</p>{/if}
 </div>
</div>
<Dialog.Root open={!!restoring} onOpenChange={o=>{if(!o)restoring=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Restore this backup?</Dialog.Title><Dialog.Description>All records, product images and files are replaced with the ones in the backup of {restoring?when(restoring.createdAt):''}. Changes made since then are lost from the lists. A safety backup of the current data is made first, so you can undo this. Team accounts, business details and the activity log stay as they are.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={async e=>{e.preventDefault();if(restoring&&await run(()=>store.restoreBackup(restoring!)))restoring=null}}><label class="grid gap-1.5"><span class="label">Type RESTORE to confirm</span><Input bind:value={confirm} required pattern="RESTORE" autocomplete="off"/></label><div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>restoring=null}>Cancel</Button><Button type="submit" variant="destructive" disabled={busy||confirm!=='RESTORE'}>{busy?'Restoring…':'Restore'}</Button></div></form>
</Dialog.Content></Dialog.Root>
<Dialog.Root open={!!deleting} onOpenChange={o=>{if(!o)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete this backup?</Dialog.Title><Dialog.Description>The backup file of {deleting?when(deleting.createdAt):''} is removed from this computer. This cannot be undone.</Dialog.Description></Dialog.Header><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>deleting=null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={async()=>{if(deleting&&await run(()=>store.deleteBackup(deleting!)))deleting=null}}>Delete</Button></div></Dialog.Content></Dialog.Root>
