<script lang="ts">
 import { onMount } from 'svelte';
 import { ArrowLeft, Copy, Download, Eye, File as FileIcon, Film, Folder, FolderPlus, HardDrive, Image as ImageIcon, Pencil, Search, Share2, Trash2, Upload } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Badge } from '$lib/components/ui/badge';
 import { api, sendFile, sendPart, type Reply } from '$lib/api';
 import { dateLabel } from '$lib/types';

 interface StorageItem { id: string; parentId?: string; type: 'folder'|'file'; name: string; mime?: string; size: number; hasThumb?: boolean; qualities?: string[]; shareToken?: string; createdByName?: string; createdAt: string; updatedAt: string }
 interface StorageList { items: StorageItem[]; breadcrumbs: StorageItem[]; usedBytes: number; limitBytes: number; unlimited: boolean }
 type VideoQuality = 'original'|'medium'|'low';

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
 let videoQuality = $state<VideoQuality>('original');
 let videoChunk = $state<number>(512 * 1024);
 let probingSpeed = $state(false);
 let measuredMbps = $state<number | null>(null);
 let imageQuality = $state<'original'|'low'>('original');
 let uploadProgress = $state<{ name: string; index: number; total: number; percent: number } | null>(null);
 let downloadProgress = $state<{ name: string; loaded: number; total: number; percent: number } | null>(null);
 let fileInput = $state<HTMLInputElement | null>(null);

 const fmtBytes = (b: number) => b < 1024 ? `${b} B` : b < 1048576 ? `${(b / 1024).toFixed(1)} KB` : b < 1073741824 ? `${(b / 1048576).toFixed(1)} MB` : `${(b / 1073741824).toFixed(2)} GB`;
 const pct = $derived(data.unlimited || data.limitBytes <= 0 ? 0 : Math.min(100, Math.round((data.usedBytes / data.limitBytes) * 100)));
 const isImage = (m?: string) => !!m?.startsWith('image/');
 const isVideo = (m?: string) => !!m?.startsWith('video/');
 const isAudio = (m?: string) => !!m?.startsWith('audio/');
 const isPdf = (m?: string) => m === 'application/pdf';
 const fileUrl = (id: string, inline = false, quality?: string, chunk?: number) => {
  const qs = new URLSearchParams();
  if (inline) qs.set('inline', '1');
  if (quality && quality !== 'original') qs.set('quality', quality);
  if (chunk && chunk > 0) qs.set('chunk', String(chunk));
  const s = qs.toString();
  return `/api/storage/${id}/file${s ? `?${s}` : ''}`;
 };
 const shareUrl = (tok: string) => `${location.origin}/share/${tok}`;

 function pickBySpeed(item: StorageItem, mbps: number): { quality: VideoQuality; chunk: number } {
  const q = item.qualities ?? ['original'];
  const conn = (navigator as unknown as { connection?: { saveData?: boolean } }).connection;
  let want: VideoQuality = 'original';
  let chunk = 2 * 1024 * 1024;
  if (conn?.saveData || mbps < 2) {
   want = 'low';
   chunk = 256 * 1024;
  } else if (mbps < 6 || (item.size > 150 * 1024 * 1024 && mbps < 10)) {
   want = 'medium';
   chunk = 768 * 1024;
  }
  if (want === 'low' && q.includes('low')) return { quality: 'low', chunk };
  if ((want === 'low' || want === 'medium') && q.includes('medium')) return { quality: 'medium', chunk };
  return { quality: 'original', chunk };
 }

 function detectConnectionQuality(item: StorageItem): VideoQuality {
  const q = item.qualities ?? ['original'];
  const conn = (navigator as unknown as { connection?: { effectiveType?: string; downlink?: number; saveData?: boolean } }).connection;
  let want: VideoQuality = 'original';
  if (conn?.saveData || conn?.effectiveType === 'slow-2g' || conn?.effectiveType === '2g' || (conn?.downlink !== undefined && conn.downlink < 1.5)) want = 'low';
  else if (conn?.effectiveType === '3g' || (conn?.downlink !== undefined && conn.downlink < 5)) want = 'medium';
  if (want === 'low' && q.includes('low')) return 'low';
  if ((want === 'low' || want === 'medium') && q.includes('medium')) return 'medium';
  return 'original';
 }

 let previewToken = 0;
 async function openPreview(item: StorageItem) {
  const token = ++previewToken;
  preview = item;
  imageQuality = 'original';
  measuredMbps = null;
  if (!isVideo(item.mime)) {
   probingSpeed = false;
   videoQuality = 'original';
   return;
  }
  videoQuality = detectConnectionQuality(item);
  videoChunk = videoQuality === 'low' ? 256 * 1024 : videoQuality === 'medium' ? 768 * 1024 : 2 * 1024 * 1024;
  probingSpeed = true;
  let current = item;
  try {
   const res = await api<Reply<StorageItem>>(`/storage/${item.id}`);
   if (token !== previewToken || preview?.id !== item.id) return;
   current = res.data;
   preview = current;
   data = { ...data, items: data.items.map(x => x.id === current.id ? current : x) };
  } catch { /* keep existing item */ }
  // Load an initial 256 KB chunk to measure real internet speed before streaming the rest.
  try {
   const q = current.qualities ?? ['original'];
   const probeQuality: VideoQuality = q.includes('low') ? 'low' : q.includes('medium') ? 'medium' : 'original';
   const t0 = performance.now();
   const r = await fetch(fileUrl(current.id, true, probeQuality), { headers: { Range: 'bytes=0-262143' }, credentials: 'same-origin' });
   if (r.ok || r.status === 206) {
    const buf = await r.arrayBuffer();
    const sec = Math.max(0.01, (performance.now() - t0) / 1000);
    const mbps = (buf.byteLength * 8) / (sec * 1_000_000);
    if (token === previewToken && preview?.id === current.id) {
     measuredMbps = Number(mbps.toFixed(1));
     const picked = pickBySpeed(current, mbps);
     videoQuality = picked.quality;
     videoChunk = picked.chunk;
    }
   }
  } catch { /* fall back to navigator.connection */ }
  if (token === previewToken) probingSpeed = false;
  // If 720p/360p copies are still transcoding in the background, refresh qualities while open.
  if ((current.qualities?.length ?? 1) < 3) {
   const poll = async () => {
    for (let i = 0; i < 20; i++) {
     await new Promise(r => setTimeout(r, 3000));
     if (token !== previewToken || preview?.id !== current.id) return;
     try {
      const r = await api<Reply<StorageItem>>(`/storage/${current.id}`);
      if (token !== previewToken || preview?.id !== current.id) return;
      if ((r.data.qualities?.length ?? 1) > (preview?.qualities?.length ?? 1)) {
       preview = r.data;
       data = { ...data, items: data.items.map(x => x.id === r.data.id ? r.data : x) };
       if ((r.data.qualities?.length ?? 1) >= 3) return;
      }
     } catch { return; }
    }
   };
   void poll();
  }
 }

 async function makeLowImage(file: File): Promise<Blob | null> {
  try {
   const bmp = await createImageBitmap(file, { imageOrientation: 'from-image' });
   try {
    const scale = Math.min(1, 480 / Math.max(bmp.width, bmp.height));
    const w = Math.max(1, Math.round(bmp.width * scale)), h = Math.max(1, Math.round(bmp.height * scale));
    const canvas = document.createElement('canvas');
    canvas.width = w; canvas.height = h;
    const g = canvas.getContext('2d');
    if (!g) return null;
    g.imageSmoothingEnabled = true; g.imageSmoothingQuality = 'high';
    g.drawImage(bmp, 0, 0, w, h);
    for (const q of [0.68, 0.5, 0.35]) {
     const b = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/jpeg', q));
     if (b && b.size < 400_000) return b;
    }
   } finally { bmp.close(); }
  } catch { /* ignore unsupported image formats */ }
  return null;
 }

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

 const storageChunk = 8 * 1024 * 1024;
 const maxStorageFileBytes = 2 * 1024 ** 3;

 async function uploadInParts(file: File, thumb: Blob | null, index: number, totalFiles: number) {
  const start = await api<Reply<{ id: string; chunk: number }>>('/storage/uploads', 'POST', {
   name: file.name,
   size: file.size,
   mime: file.type,
   parentId
  });
  const { id, chunk } = start.data;
  const partSize = chunk || storageChunk;
  let at = 0, tries = 0;
  while (at < file.size) {
   const end = Math.min(file.size, at + partSize);
   try {
    const r = await sendPart(`/storage/uploads/${id}?offset=${at}`, file.slice(at, end), loaded => {
     uploadProgress = { name: file.name, index, total: totalFiles, percent: Math.min(99, Math.round(((at + loaded) * 100) / file.size)) };
    });
    at = r.status === 409 ? r.received : end;
    tries = 0;
    uploadProgress = { name: file.name, index, total: totalFiles, percent: Math.min(99, Math.round((at * 100) / file.size)) };
   } catch (e) {
    const status = (e as { status?: number }).status;
    if (++tries > 4 || (status && status < 500 && status !== 408 && status !== 429)) {
     void api(`/storage/uploads/${id}`, 'DELETE').catch(() => {});
     throw e;
    }
    await new Promise(r => setTimeout(r, 1000 * 2 ** tries));
   }
  }
  const fd = new FormData();
  if (thumb) fd.append('thumb', thumb, 'thumb.jpg');
  uploadProgress = { name: file.name, index, total: totalFiles, percent: 100 };
  await sendFile(`/storage/uploads/${id}/finish`, fd, () => {});
 }

 async function uploadFiles(e: Event) {
  const files = (e.currentTarget as HTMLInputElement).files;
  if (!files?.length) return;
  let projected = data.usedBytes;
  for (let i = 0; i < files.length; i++) {
   const f = files[i];
   if (f.size <= 0) {
    toast.error(`${f.name} is empty.`);
    if (fileInput) fileInput.value = '';
    return;
   }
   if (f.size > maxStorageFileBytes) {
    toast.error(`${f.name} is over 2 GB. Choose a smaller file.`);
    if (fileInput) fileInput.value = '';
    return;
   }
   if (!data.unlimited && projected + f.size > data.limitBytes) {
    const left = Math.max(0, data.limitBytes - projected);
    toast.error(`Not enough storage for ${f.name} (${fmtBytes(f.size)} needed, ${fmtBytes(left)} left).`);
    if (fileInput) fileInput.value = '';
    return;
   }
   projected += f.size;
  }
  busy = true;
  try {
   for (let i = 0; i < files.length; i++) {
    const file = files[i];
    uploadProgress = { name: file.name, index: i + 1, total: files.length, percent: 0 };
    const thumb = file.type.startsWith('image/') ? await makeLowImage(file) : null;
    if (file.size > storageChunk) {
     await uploadInParts(file, thumb, i + 1, files.length);
    } else {
     const fd = new FormData();
     fd.append('file', file);
     if (parentId) fd.append('parentId', parentId);
     if (thumb) fd.append('thumb', thumb, 'thumb.jpg');
     await sendFile('/storage/files', fd, p => {
      uploadProgress = { name: file.name, index: i + 1, total: files.length, percent: p };
     });
    }
   }
   toast.success(files.length > 1 ? `${files.length} files uploaded` : 'File uploaded');
   await load();
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   uploadProgress = null;
   busy = false;
   if (fileInput) fileInput.value = '';
  }
 }

 async function downloadFile(item: StorageItem, quality?: string) {
  downloadProgress = { name: item.name, loaded: 0, total: item.size || 0, percent: 0 };
  try {
   const res = await fetch(fileUrl(item.id, false, quality), { credentials: 'same-origin' });
   if (!res.ok) {
    const body = await res.json().catch(() => ({}));
    throw new Error(body.error || 'Download failed');
   }
   const total = Number(res.headers.get('Content-Length')) || item.size || 0;
   const reader = res.body?.getReader();
   const chunks: BlobPart[] = [];
   let loaded = 0;
   if (reader) {
    while (true) {
     const { done, value } = await reader.read();
     if (done) break;
     if (value) {
      chunks.push(value);
      loaded += value.byteLength;
      downloadProgress = { name: item.name, loaded, total, percent: total > 0 ? Math.min(100, Math.round((loaded * 100) / total)) : 0 };
     }
    }
   }
   const blob = chunks.length ? new Blob(chunks, { type: item.mime || 'application/octet-stream' }) : await res.blob();
   const url = URL.createObjectURL(blob);
   const a = document.createElement('a');
   a.href = url;
   a.download = item.name;
   document.body.appendChild(a);
   a.click();
   a.remove();
   setTimeout(() => URL.revokeObjectURL(url), 1000);
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   downloadProgress = null;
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

 {#if uploadProgress}
  <div class="grid gap-1.5 rounded-lg border bg-muted/30 p-3">
   <div class="flex items-center justify-between text-sm">
    <span class="truncate font-medium">Uploading {uploadProgress.name}{uploadProgress.total > 1 ? ` (${uploadProgress.index}/${uploadProgress.total})` : ''}</span>
    <span class="tabular-nums text-muted-foreground">{uploadProgress.percent}%</span>
   </div>
   <div class="h-2 w-full overflow-hidden rounded-full bg-muted">
    <div class="h-full bg-black transition-all" style={`width:${uploadProgress.percent}%`}></div>
   </div>
  </div>
 {/if}

 {#if downloadProgress}
  <div class="grid gap-1.5 rounded-lg border bg-muted/30 p-3">
   <div class="flex items-center justify-between text-sm">
    <span class="truncate font-medium">Downloading {downloadProgress.name}</span>
    <span class="tabular-nums text-muted-foreground">{downloadProgress.total > 0 ? `${fmtBytes(downloadProgress.loaded)} / ${fmtBytes(downloadProgress.total)} · ${downloadProgress.percent}%` : fmtBytes(downloadProgress.loaded)}</span>
   </div>
   <div class="h-2 w-full overflow-hidden rounded-full bg-muted">
    <div class="h-full bg-black transition-all" style={`width:${downloadProgress.percent}%`}></div>
   </div>
  </div>
 {/if}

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
       <button type="button" class="grid size-10 shrink-0 place-items-center overflow-hidden rounded-md bg-muted hover:bg-muted/80" onclick={() => openPreview(item)}>
        {#if isImage(item.mime)}<img src={fileUrl(item.id, true, item.hasThumb ? 'low' : undefined)} alt={item.name} loading="lazy" class="size-full object-cover"/>
        {:else if isVideo(item.mime)}<Film class="size-5"/>
        {:else}<FileIcon class="size-5"/>{/if}
       </button>
      {/if}
      <div class="min-w-0 flex-1">
       {#if item.type === 'folder'}
        <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" onclick={() => openFolder(item.id)}>{item.name}</button>
       {:else}
        <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" onclick={() => openPreview(item)}>{item.name}</button>
       {/if}
       <p class="label truncate">
        {item.type === 'folder' ? 'Folder' : fmtBytes(item.size)} · {dateLabel(item.updatedAt)}
       </p>
       {#if item.shareToken}<Badge variant="outline" class="mt-1">Shared</Badge>{/if}
      </div>
     </div>
     <div class="flex flex-wrap items-center justify-end gap-1 border-t pt-2">
      {#if item.type === 'file'}
       <Button variant="ghost" size="icon-sm" title="Preview" onclick={() => openPreview(item)}><Eye class="size-4"/></Button>
       <Button variant="ghost" size="icon-sm" title="Download" disabled={!!downloadProgress} onclick={() => downloadFile(item)}><Download class="size-4"/></Button>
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
     <img src={fileUrl(p.id, true, imageQuality === 'low' && p.hasThumb ? 'low' : undefined)} alt={p.name} class="max-h-[70vh] w-full rounded-md object-contain bg-muted/40"/>
     {#if p.hasThumb}
      <div class="flex items-center gap-1.5 text-xs">
       <span class="label">Quality:</span>
       <Button size="sm" variant={imageQuality === 'original' ? 'default' : 'outline'} onclick={() => imageQuality = 'original'}>Original</Button>
       <Button size="sm" variant={imageQuality === 'low' ? 'default' : 'outline'} onclick={() => imageQuality = 'low'}>Low (small)</Button>
      </div>
     {/if}
    {:else if isVideo(p.mime)}
     {#if probingSpeed}
      <div class="flex h-48 items-center justify-center rounded-md bg-black/90 text-sm text-white/80">Loading initial chunk &amp; checking internet speed…</div>
     {:else}
      {#key `${videoQuality}:${videoChunk}`}
       <video src={fileUrl(p.id, true, videoQuality, videoChunk)} controls class="max-h-[70vh] w-full rounded-md bg-black"><track kind="captions"/></video>
      {/key}
     {/if}
     <div class="flex flex-wrap items-center gap-1.5 text-xs">
      <span class="label">Quality (auto by internet{measuredMbps !== null ? ` · ${measuredMbps} Mbps` : ''}):</span>
      {#each (p.qualities ?? ['original']) as q (q)}
       <Button size="sm" variant={videoQuality === q ? 'default' : 'outline'} class="capitalize" onclick={() => videoQuality = q as VideoQuality}>{q}</Button>
      {/each}
     </div>
    {:else if isAudio(p.mime)}
     <audio src={fileUrl(p.id, true)} controls class="w-full"></audio>
    {:else if isPdf(p.mime)}
     <iframe src={fileUrl(p.id, true)} title={p.name} class="h-[70vh] w-full rounded-md border"></iframe>
    {:else}
     <p class="label py-8 text-center">Preview is not available for this file type.</p>
    {/if}
    <div class="flex justify-end gap-2">
     <Button variant="outline" disabled={!!downloadProgress} onclick={() => downloadFile(p)}><Download data-icon="inline-start"/>Download</Button>
    </div>
   </div>
  {/if}
 </Dialog.Content>
</Dialog.Root>
