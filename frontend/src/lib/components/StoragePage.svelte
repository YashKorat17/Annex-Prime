<script lang="ts">
 import { onMount } from 'svelte';
 import { ArrowLeft, Copy, Download, Eye, File as FileIcon, Film, Folder, FolderPlus, HardDrive, Image as ImageIcon, Pencil, Search, Share2, Trash2, Upload } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Badge } from '$lib/components/ui/badge';
 import { api, type Reply } from '$lib/api';
 import { dateLabel } from '$lib/types';

 interface StorageItem { id: string; parentId?: string; type: 'folder'|'file'; name: string; mime?: string; size: number; shareToken?: string; createdByName?: string; createdAt: string; updatedAt: string }
 interface StorageList { items: StorageItem[]; breadcrumbs: StorageItem[]; usedBytes: number; limitBytes: number; unlimited: boolean }

 let parentId = $state('');
 let q = $state('');
 let data = $state<StorageList>({ items: [], breadcrumbs: [], usedBytes: 0, limitBytes: 200 << 20, unlimited: false });
 let loading = $state(true);
 let busy = $state(false);
 let folderOpen = $state(false);
 let folderName = $state('');
 let renaming = $state<StorageItem | null>(null);
 let renameText = $state('');
 let sharing = $state<StorageItem | null>(null);
 let preview = $state<StorageItem | null>(null);
 let fileInput = $state<HTMLInputElement | null>(null);

 const fmtBytes = (b: number) => b < 1024 ? `${b} B` : b < 1048576 ? `${(b / 1024).toFixed(1)} KB` : b < 1073741824 ? `${(b / 1048576).toFixed(1)} MB` : `${(b / 1073741824).toFixed(2)} GB`;
 const pct = $derived(data.unlimited || data.limitBytes <= 0 ? 0 : Math.min(100, Math.round((data.usedBytes / data.limitBytes) * 100)));
 const isImage = (m?: string) => !!m?.startsWith('image/');
 const isVideo = (m?: string) => !!m?.startsWith('video/');
 const isAudio = (m?: string) => !!m?.startsWith('audio/');
 const isPdf = (m?: string) => m === 'application/pdf';
 const fileUrl = (id: string, inline = false) => `/api/storage/${id}/file${inline ? '?inline=1' : ''}`;
 const shareUrl = (tok: string) => `${location.origin}/share/${tok}`;

 async function load(pid = parentId) {
  loading = true;
  try {
   const qs = new URLSearchParams();
   if (pid) qs.set('parent', pid);
   if (q.trim()) qs.set('q', q.trim());
   data = (await api<Reply<StorageList>>(`/storage?${qs.toString()}`)).data;
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   loading = false;
  }
 }

 onMount(() => { void load(''); });

 function openFolder(id: string) {
  parentId = id;
  q = '';
  void load(id);
 }

 async function makeFolder(e: SubmitEvent) {
  e.preventDefault();
  if (!folderName.trim()) return;
  busy = true;
  try {
   await api('/storage/folders', 'POST', { parentId, name: folderName.trim() });
   folderName = '';
   folderOpen = false;
   toast.success('Folder created');
   await load();
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   busy = false;
  }
 }

 async function uploadFiles(e: Event) {
  const files = (e.currentTarget as HTMLInputElement).files;
  if (!files?.length) return;
  busy = true;
  try {
   for (const file of files) {
    const fd = new FormData();
    fd.append('file', file);
    if (parentId) fd.append('parentId', parentId);
    const res = await fetch('/api/storage/files', { method: 'POST', body: fd, credentials: 'same-origin' });
    const body = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(body.error || 'Upload failed');
   }
   toast.success(files.length > 1 ? `${files.length} files uploaded` : 'File uploaded');
   await load();
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   busy = false;
   if (fileInput) fileInput.value = '';
  }
 }

 async function saveRename(e: SubmitEvent) {
  e.preventDefault();
  if (!renaming || !renameText.trim()) return;
  busy = true;
  try {
   await api(`/storage/${renaming.id}`, 'PATCH', { name: renameText.trim() });
   renaming = null;
   toast.success('Renamed');
   await load();
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   busy = false;
  }
 }

 async function remove(item: StorageItem) {
  busy = true;
  try {
   await api(`/storage/${item.id}`, 'DELETE');
   toast.success('Deleted');
   await load();
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   busy = false;
  }
 }

 async function toggleShare(item: StorageItem, enabled: boolean) {
  busy = true;
  try {
   const r = await api<Reply<StorageItem>>(`/storage/${item.id}/share`, 'POST', { enabled });
   sharing = r.data;
   toast.success(r.message);
   await load();
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   busy = false;
  }
 }

 async function copyLink(tok: string) {
  try {
   await navigator.clipboard.writeText(shareUrl(tok));
   toast.success('Share link copied');
  } catch {
   toast.error('Could not copy link');
  }
 }
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border p-4">
  <div class="flex items-center gap-3">
   <span class="grid size-10 place-items-center rounded-lg bg-black text-white"><HardDrive class="size-5"/></span>
   <div>
    <h2 class="text-lg font-semibold">Storage</h2>
    <p class="label">
     {fmtBytes(data.usedBytes)} used of {data.unlimited ? 'Unlimited' : fmtBytes(data.limitBytes)}
    </p>
   </div>
  </div>
  <div class="flex flex-wrap items-center gap-2">
   <Button variant="outline" size="sm" disabled={busy} onclick={() => { folderName = ''; folderOpen = true; }}><FolderPlus data-icon="inline-start"/>New folder</Button>
   <Button size="sm" disabled={busy} onclick={() => fileInput?.click()}><Upload data-icon="inline-start"/>Upload files / videos</Button>
   <input bind:this={fileInput} type="file" multiple class="hidden" onchange={uploadFiles}/>
  </div>
  {#if !data.unlimited}
   <div class="w-full">
    <div class="h-2 w-full overflow-hidden rounded-full bg-muted">
     <div class={['h-full transition-all', pct >= 90 ? 'bg-destructive' : 'bg-black']} style={`width:${pct}%`}></div>
    </div>
   </div>
  {/if}
 </div>

 <div class="flex flex-wrap items-center justify-between gap-2">
  <div class="flex flex-wrap items-center gap-1 text-sm">
   <Button variant="ghost" size="sm" onclick={() => openFolder('')}>Home</Button>
   {#each data.breadcrumbs as b (b.id)}
    <span class="text-muted-foreground">/</span>
    <Button variant="ghost" size="sm" onclick={() => openFolder(b.id)}>{b.name}</Button>
   {/each}
  </div>
  <label class="relative w-full sm:w-64">
   <Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/>
   <Input class="pl-8" placeholder="Search files and folders" bind:value={q} oninput={() => void load()}/>
  </label>
 </div>

 {#if loading}
  <p class="label py-12 text-center">Loading storage…</p>
 {:else if !data.items.length}
  <div class="grid justify-items-center gap-2 rounded-lg border border-dashed py-14 text-center">
   <HardDrive class="text-muted-foreground size-8"/>
   <p class="font-medium">No files or folders here yet</p>
   <p class="label">Upload files, photos or videos, or create a folder to organize them.</p>
  </div>
 {:else}
  <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
   {#each data.items as item (item.id)}
    <div class="flex flex-col justify-between gap-3 rounded-lg border p-3">
     <div class="flex items-start gap-2.5">
      {#if item.type === 'folder'}
       <button type="button" class="grid size-10 shrink-0 place-items-center rounded-md bg-muted hover:bg-muted/80" onclick={() => openFolder(item.id)}>
        <Folder class="size-5"/>
       </button>
      {:else}
       <button type="button" class="grid size-10 shrink-0 place-items-center rounded-md bg-muted hover:bg-muted/80" onclick={() => preview = item}>
        {#if isImage(item.mime)}<ImageIcon class="size-5"/>
        {:else if isVideo(item.mime)}<Film class="size-5"/>
        {:else}<FileIcon class="size-5"/>{/if}
       </button>
      {/if}
      <div class="min-w-0 flex-1">
       {#if item.type === 'folder'}
        <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" onclick={() => openFolder(item.id)}>{item.name}</button>
       {:else}
        <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" onclick={() => preview = item}>{item.name}</button>
       {/if}
       <p class="label truncate">
        {item.type === 'folder' ? 'Folder' : fmtBytes(item.size)} · {dateLabel(item.updatedAt)}
       </p>
       {#if item.shareToken}<Badge variant="outline" class="mt-1">Shared</Badge>{/if}
      </div>
     </div>
     <div class="flex flex-wrap items-center justify-end gap-1 border-t pt-2">
      {#if item.type === 'file'}
       <Button variant="ghost" size="icon-sm" title="Preview" onclick={() => preview = item}><Eye class="size-4"/></Button>
       <Button variant="ghost" size="icon-sm" title="Download" href={fileUrl(item.id)} download={item.name}><Download class="size-4"/></Button>
      {/if}
      <Button variant="ghost" size="icon-sm" title="Share" onclick={() => sharing = item}><Share2 class="size-4"/></Button>
      <Button variant="ghost" size="icon-sm" title="Rename" onclick={() => { renaming = item; renameText = item.name; }}><Pencil class="size-4"/></Button>
      <Button variant="ghost" size="icon-sm" title="Delete" disabled={busy} onclick={() => remove(item)}><Trash2 class="size-4"/></Button>
     </div>
    </div>
   {/each}
  </div>
 {/if}
</div>

<Dialog.Root open={folderOpen} onOpenChange={o => folderOpen = o}>
 <Dialog.Content class="sm:max-w-sm">
  <Dialog.Header><Dialog.Title>New folder</Dialog.Title></Dialog.Header>
  <form class="grid gap-3" onsubmit={makeFolder}>
   <Input bind:value={folderName} placeholder="Folder name" required maxlength={120}/>
   <div class="flex justify-end gap-2">
    <Button type="button" variant="outline" onclick={() => folderOpen = false}>Cancel</Button>
    <Button type="submit" disabled={busy || !folderName.trim()}>Create</Button>
   </div>
  </form>
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={!!renaming} onOpenChange={o => { if (!o) renaming = null; }}>
 <Dialog.Content class="sm:max-w-sm">
  <Dialog.Header><Dialog.Title>Rename</Dialog.Title></Dialog.Header>
  <form class="grid gap-3" onsubmit={saveRename}>
   <Input bind:value={renameText} required maxlength={200}/>
   <div class="flex justify-end gap-2">
    <Button type="button" variant="outline" onclick={() => renaming = null}>Cancel</Button>
    <Button type="submit" disabled={busy || !renameText.trim()}>Save</Button>
   </div>
  </form>
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={!!sharing} onOpenChange={o => { if (!o) sharing = null; }}>
 <Dialog.Content class="sm:max-w-md">
  {#if sharing}
   {@const s = sharing}
   <Dialog.Header>
    <Dialog.Title>Share {s.name}</Dialog.Title>
    <Dialog.Description>Anyone with this link can view and download {s.type === 'folder' ? 'the files in this folder' : 'this file'}.</Dialog.Description>
   </Dialog.Header>
   <div class="grid gap-3">
    {#if s.shareToken}
     <div class="flex gap-2">
      <Input readonly value={shareUrl(s.shareToken)}/>
      <Button variant="outline" onclick={() => copyLink(s.shareToken!)}><Copy data-icon="inline-start"/>Copy</Button>
     </div>
     <div class="flex justify-between">
      <Button variant="destructive" size="sm" disabled={busy} onclick={() => toggleShare(s, false)}>Turn off sharing</Button>
      <Button variant="outline" size="sm" onclick={() => sharing = null}>Done</Button>
     </div>
    {:else}
     <Button disabled={busy} onclick={() => toggleShare(s, true)}><Share2 data-icon="inline-start"/>Create share link</Button>
    {/if}
   </div>
  {/if}
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={!!preview} onOpenChange={o => { if (!o) preview = null; }}>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">
  {#if preview}
   {@const p = preview}
   <Dialog.Header>
    <Dialog.Title>{p.name}</Dialog.Title>
    <Dialog.Description>{fmtBytes(p.size)} · {p.mime || 'File'}</Dialog.Description>
   </Dialog.Header>
   <div class="grid gap-3">
    {#if isImage(p.mime)}
     <img src={fileUrl(p.id, true)} alt={p.name} class="max-h-[70vh] w-full rounded-md object-contain bg-muted/40"/>
    {:else if isVideo(p.mime)}
     <video src={fileUrl(p.id, true)} controls class="max-h-[70vh] w-full rounded-md bg-black"><track kind="captions"/></video>
    {:else if isAudio(p.mime)}
     <audio src={fileUrl(p.id, true)} controls class="w-full"></audio>
    {:else if isPdf(p.mime)}
     <iframe src={fileUrl(p.id, true)} title={p.name} class="h-[70vh] w-full rounded-md border"></iframe>
    {:else}
     <p class="label py-8 text-center">Preview is not available for this file type.</p>
    {/if}
    <div class="flex justify-end gap-2">
     <Button variant="outline" href={fileUrl(p.id)} download={p.name}><Download data-icon="inline-start"/>Download</Button>
    </div>
   </div>
  {/if}
 </Dialog.Content>
</Dialog.Root>
