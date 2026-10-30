<script lang="ts">
 import { onMount } from 'svelte';
 import { Upload, Search, Eye, Download, Trash2, FileText, FileImage, FileVideo, FileSpreadsheet, FileArchive, File as FileIcon } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { bytes, type FileMeta } from '$lib/types';
 let {store, writable}:{store:WorkspaceStore;writable:boolean}=$props();
 const videos=['.mp4','.m4v','.mov','.webm'];
 const accept=[...'.pdf,.jpg,.jpeg,.png,.webp,.gif,.txt,.csv,.doc,.docx,.xls,.xlsx,.zip'.split(','),...videos].join(',');
 const maxBytes=25*1024*1024;
 const maxVideoBytes=2*1024*1024*1024;
 let query=$state('');let loading=$state(true);let error=$state('');let uploading=$state<Record<string,number>>({});let dragging=$state(false);let deleting=$state<FileMeta|null>(null);let preview=$state<FileMeta|null>(null);
 let shown=$derived.by(()=>{const words=query.trim().toLowerCase().split(/\s+/).filter(Boolean);return store.files.filter(f=>words.every(w=>`${f.name} ${f.createdByName}`.toLowerCase().includes(w)))});
 let total=$derived(store.files.reduce((s,f)=>s+f.size,0));
 onMount(()=>{store.loadFiles().catch(e=>error=(e as Error).message).finally(()=>loading=false)});
 const viewable=(f:FileMeta)=>f.type.startsWith('image/')||f.type.startsWith('video/')||f.type==='application/pdf';
 const icon=(f:FileMeta)=>f.type.startsWith('image/')?FileImage:f.type.startsWith('video/')?FileVideo:f.type.includes('sheet')||f.type.includes('excel')||f.type.startsWith('text/csv')?FileSpreadsheet:f.type.includes('zip')?FileArchive:f.type==='application/pdf'||f.type.includes('word')||f.type.startsWith('text/')?FileText:FileIcon;
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit'}).format(new Date(at));
 // Same checks as the API, so a wrong file is refused before it is sent.
 async function upload(list:FileList|File[]|null|undefined){
  for(const file of [...(list||[])]){
   const ext=file.name.slice(file.name.lastIndexOf('.')).toLowerCase();
   if(!accept.split(',').includes(ext)){toast.error(`${file.name}: upload a PDF, image, Word, Excel, CSV, text or ZIP file, or an MP4, MOV or WebM video.`);continue}
   const video=videos.includes(ext);
   if(file.size<1||file.size>(video?maxVideoBytes:maxBytes)){toast.error(`${file.name}: ${video?'videos must be under 2 GB':'files must be under 25 MB'}.`);continue}
   uploading[file.name]=0;
   try{toast.success((await store.uploadFile(file,percent=>uploading[file.name]=percent)).message)}catch(e){toast.error(`${file.name}: ${(e as Error).message}`)}finally{delete uploading[file.name]}
  }
 }
 async function remove(){if(!deleting)return;try{toast.success((await store.deleteFile(deleting)).message);deleting=null}catch(e){toast.error((e as Error).message)}}
</script>
<div class="grid gap-4">
 {#if writable}
  <label class={['no-print grid cursor-pointer justify-items-center gap-2 rounded-lg border-2 border-dashed px-4 py-8 text-center transition-colors',dragging?'border-black bg-muted':'hover:bg-muted']}
   ondragover={e=>{e.preventDefault();dragging=true}} ondragleave={()=>dragging=false} ondrop={e=>{e.preventDefault();dragging=false;void upload(e.dataTransfer?.files)}}>
   <Upload class="size-6"/><span class="font-medium">Drop files here or choose files to upload</span><span class="label">PDF, images, Word, Excel, CSV, text or ZIP up to 25 MB each, stored with your backups · MP4, MOV or WebM videos up to 2 GB each, kept in the upload folder and not in backups</span>
   <input type="file" multiple {accept} class="sr-only" onchange={e=>{void upload(e.currentTarget.files);e.currentTarget.value=''}}/>
  </label>
  {#if Object.keys(uploading).length}<p class="label">Uploading {Object.entries(uploading).map(([name,percent])=>`${name} ${percent}%`).join(', ')}…</p>{/if}
 {/if}
 <div class="no-print flex flex-wrap items-center gap-2">
  <div class="relative min-w-56 flex-1"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search files" placeholder="Search file name or uploader…" bind:value={query}/></div>
  <span class="label">{store.files.length} files · {bytes(total)}</span>
 </div>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <div class="overflow-x-auto rounded-lg border px-2">
  {#if shown.length}<table class="data-table w-full"><thead><tr><th>File</th><th>Uploaded</th><th class="num">Size</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
   {#each shown as f (f.id)}{@const Icon=icon(f)}<tr>
    <td><div class="flex items-center gap-2.5"><Icon class="text-muted-foreground size-5 shrink-0"/><div class="min-w-0"><div class="truncate font-medium">{f.name}</div><div class="label">{f.type.split(';')[0]}</div></div></div></td>
    <td class="whitespace-nowrap">{when(f.createdAt)}<div class="label">{f.createdByName}</div></td>
    <td class="num">{bytes(f.size)}</td>
    <td class="no-print"><div class="flex justify-end gap-0.5">
     {#if viewable(f)}<Button variant="ghost" size="icon-sm" title="View" aria-label={`View ${f.name}`} onclick={()=>preview=f}><Eye/></Button>{/if}
     <Button variant="ghost" size="icon-sm" title="Download" aria-label={`Download ${f.name}`} href={`/api/files/${f.id}?download=1`} download={f.name}><Download/></Button>
     {#if writable}<Button variant="ghost" size="icon-sm" title="Delete" aria-label={`Delete ${f.name}`} onclick={()=>deleting=f}><Trash2/></Button>{/if}
    </div></td>
   </tr>{/each}
  </tbody></table>
  {:else}<p class="label px-4 py-10 text-center">{loading?'Loading files…':query?'No files match.':'No files yet.'}</p>{/if}
 </div>
</div>
<Dialog.Root open={!!preview} onOpenChange={o=>{if(!o)preview=null}}><Dialog.Content class="max-h-[94vh] sm:max-w-4xl"><Dialog.Header><Dialog.Title class="truncate pr-6">{preview?.name}</Dialog.Title><Dialog.Description>{preview?`${bytes(preview.size)} · uploaded by ${preview.createdByName}`:''}</Dialog.Description></Dialog.Header>
 {#if preview}{#if preview.type.startsWith('image/')}<img src={`/api/files/${preview.id}`} alt={preview.name} class="max-h-[70vh] w-full rounded border object-contain"/>{:else if preview.type.startsWith('video/')}<!-- svelte-ignore a11y_media_has_caption --><video src={`/api/files/${preview.id}`} controls playsinline preload="metadata" aria-label={preview.name} class="max-h-[70vh] w-full rounded border bg-black"></video>{:else}<p>PDFs open in a new tab, where the browser's PDF viewer can zoom and print.</p>{/if}
  <div class="flex justify-end gap-2"><Button variant="outline" href={`/api/files/${preview.id}`} target="_blank" rel="noopener">Open in new tab</Button><Button href={`/api/files/${preview.id}?download=1`} download={preview.name}><Download data-icon="inline-start"/>Download</Button></div>{/if}
</Dialog.Content></Dialog.Root>
<Dialog.Root open={!!deleting} onOpenChange={o=>{if(!o)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {deleting?.name}?</Dialog.Title><Dialog.Description>It disappears from this list. The file stays in storage and in backups, and the deletion is in the activity log.</Dialog.Description></Dialog.Header><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>deleting=null}>Keep</Button><Button variant="destructive" onclick={remove}>Delete</Button></div></Dialog.Content></Dialog.Root>
