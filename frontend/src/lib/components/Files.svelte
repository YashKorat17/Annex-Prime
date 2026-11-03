<script lang="ts">
 import { onMount } from 'svelte';
 import { Upload, Search, Eye, Download, Trash2, FileText, FileImage, FileVideo, FileSpreadsheet, FileArchive, File as FileIcon, Folder as FolderIcon, FolderPlus, FolderInput, Pencil, ChevronRight } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { route, go } from '$lib/router.svelte';
 import { bytes, type FileMeta, type Folder } from '$lib/types';
 let {store, writable}:{store:WorkspaceStore;writable:boolean}=$props();
 const videos=['.mp4','.m4v','.mov','.webm'];
 const accept=[...'.pdf,.jpg,.jpeg,.png,.webp,.gif,.txt,.csv,.doc,.docx,.xls,.xlsx,.zip'.split(','),...videos].join(',');
 const maxBytes=25*1024*1024;
 const maxVideoBytes=2*1024*1024*1024;
 let query=$state('');let loading=$state(true);let error=$state('');let uploading=$state<Record<string,number>>({});let dragging=$state(false);let deleting=$state<FileMeta|null>(null);let preview=$state<FileMeta|null>(null);
 // Folders: the open one is in the address (/files?folder=<id>), so a reload or a link keeps it; blank is the top.
 let byId=$derived(new Map(store.folders.map(f=>[f.id,f])));
 let here=$derived(byId.has(route.query.get('folder')??'')?route.query.get('folder')!:'');
 // A folder's way down from the top; counted, so a looped pair of folders cannot hang the page.
 const trail=(id:string)=>{const t:Folder[]=[];for(let f=byId.get(id);f&&t.length<=store.folders.length;f=byId.get(f.parent))t.unshift(f);return t};
 const pathOf=(id:string)=>['Files',...trail(id).map(f=>f.name)].join(' / ');
 const open=(id:string)=>{query='';go(id?`/files?folder=${id}`:'/files')};
 // Searching looks through every folder; otherwise the open folder shows its folders, then its files.
 let words=$derived(query.trim().toLowerCase().split(/\s+/).filter(Boolean));
 let shownFolders=$derived(words.length?store.folders.filter(f=>words.every(w=>f.name.toLowerCase().includes(w))):store.folders.filter(f=>f.parent===here));
 let shown=$derived(words.length?store.files.filter(f=>words.every(w=>`${f.name} ${f.createdByName}`.toLowerCase().includes(w))):store.files.filter(f=>(f.folder||'')===here));
 let total=$derived(store.files.reduce((s,f)=>s+f.size,0));
 const holds=(id:string)=>store.folders.filter(f=>f.parent===id).length+store.files.filter(f=>f.folder===id).length;
 // Where a folder or file may go: the top or any folder, but never a folder into itself or one inside it.
 const places=(moving?:Folder)=>[{id:'',label:'Files (top)'},...store.folders.filter(f=>!moving||!trail(f.id).some(x=>x.id===moving.id)).map(f=>({id:f.id,label:pathOf(f.id)})).sort((a,b)=>a.label.localeCompare(b.label))];
 onMount(()=>{store.loadFiles().catch(e=>error=(e as Error).message).finally(()=>loading=false)});
 const viewable=(f:FileMeta)=>f.type.startsWith('image/')||f.type.startsWith('video/')||f.type==='application/pdf';
 const icon=(f:FileMeta)=>f.type.startsWith('image/')?FileImage:f.type.startsWith('video/')?FileVideo:f.type.includes('sheet')||f.type.includes('excel')||f.type.startsWith('text/csv')?FileSpreadsheet:f.type.includes('zip')?FileArchive:f.type==='application/pdf'||f.type.includes('word')||f.type.startsWith('text/')?FileText:FileIcon;
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit'}).format(new Date(at));
 // Same checks as the API, so a wrong file is refused before it is sent. Uploads go into the open folder.
 async function upload(list:FileList|File[]|null|undefined){
  const folder=here;
  for(const file of [...(list||[])]){
   const ext=file.name.slice(file.name.lastIndexOf('.')).toLowerCase();
   if(!accept.split(',').includes(ext)){toast.error(`${file.name}: upload a PDF, image, Word, Excel, CSV, text or ZIP file, or an MP4, MOV or WebM video.`);continue}
   const video=videos.includes(ext);
   if(file.size<1||file.size>(video?maxVideoBytes:maxBytes)){toast.error(`${file.name}: ${video?'videos must be under 2 GB':'files must be under 25 MB'}.`);continue}
   uploading[file.name]=0;
   try{toast.success((await store.uploadFile(file,folder,percent=>uploading[file.name]=percent)).message)}catch(e){toast.error(`${file.name}: ${(e as Error).message}`)}finally{delete uploading[file.name]}
  }
 }
 async function remove(){if(!deleting)return;try{toast.success((await store.deleteFile(deleting)).message);deleting=null}catch(e){toast.error((e as Error).message)}}
 // One dialog makes a folder (no folder given) or renames and moves one.
 let editing=$state<{folder?:Folder;name:string;parent:string}|null>(null);let folderBusy=$state(false);
 async function saveFolder(e:SubmitEvent){e.preventDefault();if(!editing)return;folderBusy=true;try{toast.success((await store.saveFolder({name:editing.name.trim(),parent:editing.parent},editing.folder?.id)).message);editing=null}catch(err){toast.error((err as Error).message)}finally{folderBusy=false}}
 let dropping=$state<Folder|null>(null);
 async function deleteFolder(){if(!dropping)return;const f=dropping;try{toast.success((await store.deleteFolder(f)).message);dropping=null;if(here===f.id)open(f.parent)}catch(e){toast.error((e as Error).message)}}
 let moving=$state<{file:FileMeta;to:string}|null>(null);
 async function moveFile(){if(!moving)return;try{toast.success((await store.moveFile(moving.file,moving.to)).message);moving=null}catch(e){toast.error((e as Error).message)}}
</script>
<div class="grid gap-4">
 {#if writable}
  <label class={['no-print grid cursor-pointer justify-items-center gap-2 rounded-lg border-2 border-dashed px-4 py-8 text-center transition-colors',dragging?'border-black bg-muted':'hover:bg-muted']}
   ondragover={e=>{e.preventDefault();dragging=true}} ondragleave={()=>dragging=false} ondrop={e=>{e.preventDefault();dragging=false;void upload(e.dataTransfer?.files)}}>
   <Upload class="size-6"/><span class="font-medium">Drop files here or choose files to upload{here?` into ${byId.get(here)?.name}`:''}</span><span class="label">PDF, images, Word, Excel, CSV, text or ZIP up to 25 MB each, stored with your backups · MP4, MOV or WebM videos up to 2 GB each, kept in the upload folder and not in backups</span>
   <input type="file" multiple {accept} class="sr-only" onchange={e=>{void upload(e.currentTarget.files);e.currentTarget.value=''}}/>
  </label>
  {#if Object.keys(uploading).length}<p class="label">Uploading {Object.entries(uploading).map(([name,percent])=>`${name} ${percent}%`).join(', ')}…</p>{/if}
 {/if}
 <div class="no-print flex flex-wrap items-center gap-2">
  <div class="relative min-w-56 flex-1"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search files" placeholder="Search files and folders in every folder…" bind:value={query}/></div>
  {#if writable}<Button variant="outline" onclick={()=>editing={name:'',parent:here}}><FolderPlus data-icon="inline-start"/>New folder</Button>{/if}
  <span class="label">{store.files.length} files · {bytes(total)}</span>
 </div>
 {#if !words.length}<nav aria-label="Folder" class="flex flex-wrap items-center gap-1 text-sm">
  <button class={['rounded px-1.5 py-0.5 hover:bg-muted',!here&&'font-semibold']} onclick={()=>open('')}>Files</button>
  {#each trail(here) as f (f.id)}<ChevronRight class="text-muted-foreground size-4"/><button class={['rounded px-1.5 py-0.5 hover:bg-muted',f.id===here&&'font-semibold']} onclick={()=>open(f.id)}>{f.name}</button>{/each}
 </nav>{/if}
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <div class="overflow-x-auto rounded-lg border px-2">
  {#if shown.length||shownFolders.length}<table class="data-table w-full"><thead><tr><th>Name</th><th>Uploaded</th><th class="num">Size</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
   {#each shownFolders as f (f.id)}<tr>
    <td><button class="flex w-full items-center gap-2.5 text-left" onclick={()=>open(f.id)}><FolderIcon class="size-5 shrink-0 fill-amber-100 text-amber-600"/><div class="min-w-0"><div class="truncate font-medium">{f.name}</div><div class="label">{words.length?pathOf(f.parent):`${holds(f.id)} item${holds(f.id)===1?'':'s'}`}</div></div></button></td>
    <td class="whitespace-nowrap">{when(f.createdAt)}</td>
    <td class="num">—</td>
    <td class="no-print">{#if writable}<div class="flex justify-end gap-0.5">
     <Button variant="ghost" size="icon-sm" title="Rename or move" aria-label={`Rename or move ${f.name}`} onclick={()=>editing={folder:f,name:f.name,parent:f.parent}}><Pencil/></Button>
     <Button variant="ghost" size="icon-sm" title="Delete folder" aria-label={`Delete folder ${f.name}`} onclick={()=>dropping=f}><Trash2/></Button>
    </div>{/if}</td>
   </tr>{/each}
   {#each shown as f (f.id)}{@const Icon=icon(f)}<tr>
    <td><div class="flex items-center gap-2.5"><Icon class="text-muted-foreground size-5 shrink-0"/><div class="min-w-0"><div class="truncate font-medium">{f.name}</div><div class="label">{words.length?pathOf(f.folder||''):f.type.split(';')[0]}</div></div></div></td>
    <td class="whitespace-nowrap">{when(f.createdAt)}<div class="label">{f.createdByName}</div></td>
    <td class="num">{bytes(f.size)}</td>
    <td class="no-print"><div class="flex justify-end gap-0.5">
     {#if viewable(f)}<Button variant="ghost" size="icon-sm" title="View" aria-label={`View ${f.name}`} onclick={()=>preview=f}><Eye/></Button>{/if}
     <Button variant="ghost" size="icon-sm" title="Download" aria-label={`Download ${f.name}`} href={`/api/files/${f.id}?download=1`} download={f.name}><Download/></Button>
     {#if writable}<Button variant="ghost" size="icon-sm" title="Move to folder" aria-label={`Move ${f.name}`} onclick={()=>moving={file:f,to:f.folder||''}}><FolderInput/></Button>
      <Button variant="ghost" size="icon-sm" title="Delete" aria-label={`Delete ${f.name}`} onclick={()=>deleting=f}><Trash2/></Button>{/if}
    </div></td>
   </tr>{/each}
  </tbody></table>
  {:else}<p class="label px-4 py-10 text-center">{loading?'Loading files…':query?'No files or folders match.':here?'This folder is empty.':'No files yet.'}</p>{/if}
 </div>
</div>
<Dialog.Root open={!!preview} onOpenChange={o=>{if(!o)preview=null}}><Dialog.Content class="max-h-[94vh] sm:max-w-4xl"><Dialog.Header><Dialog.Title class="truncate pr-6">{preview?.name}</Dialog.Title><Dialog.Description>{preview?`${bytes(preview.size)} · uploaded by ${preview.createdByName}`:''}</Dialog.Description></Dialog.Header>
 {#if preview}{#if preview.type.startsWith('image/')}<img src={`/api/files/${preview.id}`} alt={preview.name} class="max-h-[70vh] w-full rounded border object-contain"/>{:else if preview.type.startsWith('video/')}<!-- svelte-ignore a11y_media_has_caption --><video src={`/api/files/${preview.id}`} controls playsinline preload="metadata" aria-label={preview.name} class="max-h-[70vh] w-full rounded border bg-black"></video>{:else}<p>PDFs open in a new tab, where the browser's PDF viewer can zoom and print.</p>{/if}
  <div class="flex justify-end gap-2"><Button variant="outline" href={`/api/files/${preview.id}`} target="_blank" rel="noopener">Open in new tab</Button><Button href={`/api/files/${preview.id}?download=1`} download={preview.name}><Download data-icon="inline-start"/>Download</Button></div>{/if}
</Dialog.Content></Dialog.Root>
<Dialog.Root open={!!deleting} onOpenChange={o=>{if(!o)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {deleting?.name}?</Dialog.Title><Dialog.Description>It disappears from this list. The file stays in storage and in backups, and the deletion is in the activity log.</Dialog.Description></Dialog.Header><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>deleting=null}>Keep</Button><Button variant="destructive" onclick={remove}>Delete</Button></div></Dialog.Content></Dialog.Root>
<Dialog.Root open={!!editing} onOpenChange={o=>{if(!o)editing=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>{editing?.folder?`Rename or move ${editing.folder.name}`:'New folder'}</Dialog.Title><Dialog.Description>Folders hold files and other folders.</Dialog.Description></Dialog.Header>
 {#if editing}<form class="grid gap-3" onsubmit={saveFolder}>
  <label class="grid gap-1.5"><span class="label">Name</span><Input bind:value={editing.name} required maxlength={100} placeholder="Bills 2026"/></label>
  <label class="grid gap-1.5"><span class="label">Inside</span><select class="select" bind:value={editing.parent}>{#each places(editing.folder) as p (p.id)}<option value={p.id}>{p.label}</option>{/each}</select></label>
  <div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>editing=null}>Cancel</Button><Button type="submit" disabled={folderBusy}>{folderBusy?'Saving…':'Save folder'}</Button></div>
 </form>{/if}
</Dialog.Content></Dialog.Root>
<Dialog.Root open={!!dropping} onOpenChange={o=>{if(!o)dropping=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete folder {dropping?.name}?</Dialog.Title><Dialog.Description>Its files and folders move up into {dropping?pathOf(dropping.parent):''}. Nothing inside is deleted.</Dialog.Description></Dialog.Header><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>dropping=null}>Keep</Button><Button variant="destructive" onclick={deleteFolder}>Delete folder</Button></div></Dialog.Content></Dialog.Root>
<Dialog.Root open={!!moving} onOpenChange={o=>{if(!o)moving=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Move {moving?.file.name}</Dialog.Title><Dialog.Description>Choose the folder it goes in.</Dialog.Description></Dialog.Header>
 {#if moving}<label class="grid gap-1.5"><span class="label">Folder</span><select class="select" bind:value={moving.to}>{#each places() as p (p.id)}<option value={p.id}>{p.label}</option>{/each}</select></label>
  <div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>moving=null}>Cancel</Button><Button onclick={moveFile}>Move</Button></div>{/if}
</Dialog.Content></Dialog.Root>
