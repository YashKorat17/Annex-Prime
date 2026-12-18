<script lang="ts">
 import { untrack } from 'svelte';
 import { Copy, Download, Ellipsis, Eye, File as FileIcon, FileBox, FilePlus2, FileText, Film, Folder, FolderPlus, HardDrive, Lock, Pencil, RefreshCw, RotateCcw, Search, Share2, Tags, Trash2, Upload, UserRoundCheck } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Badge } from '$lib/components/ui/badge';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Progress } from '$lib/components/ui/progress';
 import SettingToggle from './SettingToggle.svelte';
 import StorageAccess from './StorageAccess.svelte';
 import StorageDetails from './StorageDetails.svelte';
 import { api, type Reply } from '$lib/api';
 import { download, fileUrl, sizeText, stonesText, stonesTotal, uploadFile, type StorageItem, type StorageList } from '$lib/storage';
 import { viewImages } from '$lib/imageview.svelte';
 import { bytes, dateLabel, grams, imageSrc } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The company's files and folders, CAD designs among them (their pages were one of their own until v1.74): what a file is in
 // (category, weight, stones, pictures) shows on it. What a person may do comes with each item, so a button they may not use is
 // not there; the API checks every one of them again.
 type VideoQuality = 'original'|'medium'|'low';
 let {store}:{store:WorkspaceStore}=$props();
 let parentId = $state('');
 let q = $state('');
 let category = $state('');
 // '' every file, new: with details and not yet taken by anybody who only downloads, done: taken.
 let taken = $state<''|'new'|'done'>('');
 let data = $state<StorageList>({ items: [], breadcrumbs: [], usedBytes: 0, limitBytes: 200 << 20, unlimited: false, categories: [], waiting: 0, canAdd: false, canManage: false });
 let loading = $state(true);
 let failed = $state('');
 let busy = $state(false);
 let folderOpen = $state(false);
 let folderName = $state('');
 let renaming = $state<StorageItem | null>(null);
 let renameText = $state('');
 let sharing = $state<StorageItem | null>(null);
 let shareOnce = $state(false);
 let deleting = $state<StorageItem | null>(null);
 let detailing = $state<StorageItem | 'new' | null>(null);
 let allowing = $state<StorageItem | null>(null);
 let preview = $state<StorageItem | null>(null);
 let videoQuality = $state<VideoQuality>('original');
 let videoChunk = $state<number>(512 * 1024);
 let probingSpeed = $state(false);
 let measuredMbps = $state<number | null>(null);
 let imageQuality = $state<'original'|'low'>('original');
 let uploading = $state<{ name: string; files: number; loaded: number; total: number; startedAt: number } | null>(null);
 let fileInput = $state<HTMLInputElement | null>(null);
 let replaceInput = $state<HTMLInputElement | null>(null);
 let replacing: StorageItem | null = null;

 const pct = $derived(data.unlimited || data.limitBytes <= 0 ? 0 : Math.min(100, Math.round((data.usedBytes / data.limitBytes) * 100)));
 const anywhere = $derived(!!(q.trim() || category || taken));
 const isImage = (m?: string) => !!m?.startsWith('image/');
 const isVideo = (m?: string) => !!m?.startsWith('video/');
 const isAudio = (m?: string) => !!m?.startsWith('audio/');
 const isPdf = (m?: string) => m === 'application/pdf';
 const shareUrl = (tok: string) => `${location.origin}/share/${tok}`;

 // ----- the list -----
 let asked = 0;
 async function load() {
  const n = ++asked;
  try {
   const p = new URLSearchParams({ ...(parentId && !anywhere ? { parent: parentId } : {}), ...(q.trim() ? { q: q.trim() } : {}), ...(category ? { category } : {}), ...(taken ? { state: taken } : {}) });
   const r = await api<Reply<StorageList>>(`/storage?${p}`);
   if (n === asked) { data = r.data; failed = ''; }
  } catch (e) {
   if (n !== asked) return;
   // The folder went away, or was closed to this person: back to Home.
   if (parentId && (e as { status?: number }).status === 404) { parentId = ''; return; }
   failed = (e as Error).message;
  } finally {
   if (n === asked) loading = false;
  }
 }
 // Another person or tab changed a file: the list reads again. Typing in the search waits a moment.
 $effect(() => { void store.changes.storage; void parentId; void category; void taken; const t = setTimeout(() => untrack(() => void load()), q ? 250 : 0); return () => clearTimeout(t); });
 function openFolder(id: string) { q = ''; category = ''; taken = ''; parentId = id; }
 async function run(call: () => Promise<unknown>) {
  busy = true;
  try { const r = await call() as Reply; toast.success(r?.message || 'Saved'); await load(); return true; }
  catch (e) { toast.error((e as Error).message); return false; }
  finally { busy = false; }
 }
 async function makeFolder(e: SubmitEvent) {
  e.preventDefault();
  if (await run(() => api('/storage/folders', 'POST', { parentId, name: folderName.trim() }))) { folderName = ''; folderOpen = false; }
 }
 async function saveRename(e: SubmitEvent) {
  e.preventDefault();
  const r = renaming;
  if (r && await run(() => api(`/storage/${r.id}`, 'PATCH', { name: renameText.trim() }))) renaming = null;
 }
 async function remove() { const d = deleting; if (d && await run(() => api(`/storage/${d.id}`, 'DELETE'))) deleting = null; }
 async function share(item: StorageItem, enabled: boolean) {
  await run(async () => { const r = await api<Reply<StorageItem>>(`/storage/${item.id}/share`, 'POST', { enabled, once: enabled && shareOnce }); sharing = r.data; return r; });
 }
 async function copyLink(tok: string) {
  try { await navigator.clipboard.writeText(shareUrl(tok)); toast.success('Share link copied'); }
  catch { toast.error('Could not copy link'); }
 }
 // A one-time download is used up once it starts, and a new design counts as taken: the list says so a moment later.
 // A design's PDF sheet: its pictures and details, made in the browser (designpdf.ts).
 async function designPDF(item: StorageItem) { try { const { exportDesignPDF } = await import('$lib/designpdf'); await exportDesignPDF(item, store.company.name); } catch (e) { toast.error((e as Error).message); } }
 function take(item: StorageItem) { download(item); if (item.oneTime || item.specs) setTimeout(() => void load(), 1500); }

 // ----- uploads -----
 const maxBytes = 2 * 1024 ** 3;
 async function uploadFiles(e: Event & { currentTarget: HTMLInputElement }) {
  const files = [...(e.currentTarget.files ?? [])], on = replacing;
  e.currentTarget.value = ''; replacing = null;
  if (!files.length) return;
  const total = files.reduce((n, f) => n + f.size, 0), left = data.limitBytes - data.usedBytes;
  for (const f of files) {
   if (!f.size) return void toast.error(`${f.name} is empty.`);
   if (f.size > maxBytes) return void toast.error(`${f.name} is over 2 GB. Choose a smaller file.`);
  }
  if (!data.unlimited && total > left) return void toast.error(`Not enough storage: ${bytes(total)} needed, ${bytes(Math.max(0, left))} left.`);
  busy = true;
  uploading = { name: files.length > 1 ? `${files.length} files` : files[0].name, files: files.length, loaded: 0, total, startedAt: performance.now() };
  const loaded = files.map(() => 0), bad: string[] = [];
  const told = (i: number, n: number) => { loaded[i] = n; if (uploading) uploading.loaded = loaded.reduce((a, b) => a + b, 0); };
  // Four files at a time; uploadFile keeps the parts of all of them to four requests together.
  let next = 0;
  const worker = async () => {
   for (let i = next++; i < files.length; i = next++) {
    try { await uploadFile(files[i], { parentId: anywhere ? '' : parentId, replace: on?.id }, n => told(i, n)); told(i, files[i].size); }
    catch (err) { bad.push(`${files[i].name}: ${(err as Error).message}`); }
   }
  };
  await Promise.all(Array.from({ length: Math.min(4, files.length) }, worker));
  uploading = null; busy = false;
  const good = files.length - bad.length;
  if (good) toast.success(on ? 'The new file is in place' : good > 1 ? `${good} files uploaded` : 'File uploaded');
  for (const b of bad.slice(0, 3)) toast.error(b);
  await load();
 }
 const speed = $derived.by(() => { const u = uploading; if (!u?.loaded) return ''; const s = (performance.now() - u.startedAt) / 1000; return s > 1 ? ` · ${bytes(Math.round(u.loaded / s))}/s` : ''; });

 // ----- preview -----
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
  probingSpeed = false;
  videoQuality = 'original';
  // What may not be downloaded does not open either; its details still show.
  if (!isVideo(item.mime) || !item.canDownload || item.oneTime) return;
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
   const r = await fetch(fileUrl(current, { inline: true, quality: probeQuality }), { headers: { Range: 'bytes=0-262143' }, credentials: 'same-origin', cache: 'no-store' });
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
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border p-4">
  <div class="flex items-center gap-3">
   <span class="grid size-10 place-items-center rounded-lg bg-black text-white"><HardDrive class="size-5"/></span>
   <div>
    <h2 class="text-lg font-semibold">Storage</h2>
    <p class="label">{bytes(data.usedBytes)} used of {data.unlimited ? 'Unlimited' : bytes(data.limitBytes)}</p>
   </div>
  </div>
  {#if data.canAdd}<div class="flex flex-wrap items-center gap-2">
   <Button variant="outline" size="sm" disabled={busy} onclick={() => { folderName = ''; folderOpen = true; }}><FolderPlus data-icon="inline-start"/>New folder</Button>
   <Button variant="outline" size="sm" disabled={busy} onclick={() => detailing = 'new'}><FilePlus2 data-icon="inline-start"/>Upload with details</Button>
   <Button size="sm" disabled={busy} onclick={() => fileInput?.click()}><Upload data-icon="inline-start"/>Upload files</Button>
  </div>{/if}
  <input bind:this={fileInput} type="file" multiple class="hidden" aria-hidden="true" tabindex="-1" onchange={uploadFiles}/>
  <input bind:this={replaceInput} type="file" class="hidden" aria-hidden="true" tabindex="-1" onchange={uploadFiles}/>
  {#if !data.unlimited}<Progress value={pct} class="w-full"/>{/if}
 </div>

 {#if uploading}
  {@const p = Math.min(99, Math.floor(uploading.loaded * 100 / uploading.total))}
  <div class="grid gap-1.5 rounded-lg border bg-muted/30 p-3" role="status">
   <div class="flex items-center justify-between gap-3 text-sm">
    <span class="truncate font-medium">Uploading {uploading.name}</span>
    <span class="shrink-0 tabular-nums text-muted-foreground">{bytes(uploading.loaded)} / {bytes(uploading.total)}{speed} · {p}%</span>
   </div>
   <Progress value={p}/>
  </div>
 {/if}

 <div class="flex flex-wrap items-center justify-between gap-2">
  <div class="flex min-w-0 flex-wrap items-center gap-1 text-sm">
   <Button variant="ghost" size="sm" onclick={() => openFolder('')}>Home</Button>
   {#each anywhere ? [] : data.breadcrumbs as b (b.id)}
    <span class="text-muted-foreground">/</span>
    <Button variant="ghost" size="sm" class="max-w-48 truncate" onclick={() => openFolder(b.id)}>{b.name}</Button>
   {/each}
  </div>
  <div class="flex w-full flex-wrap items-center gap-2 sm:w-auto">
   {#if data.categories.length || taken}
    <Tabs.Root bind:value={taken}><Tabs.List><Tabs.Trigger value="">All</Tabs.Trigger><Tabs.Trigger value="new">New{#if data.waiting}<Badge class="ml-1.5">{data.waiting}</Badge>{/if}</Tabs.Trigger><Tabs.Trigger value="done">Downloaded</Tabs.Trigger></Tabs.List></Tabs.Root>
   {/if}
   {#if data.categories.length}
    <NativeSelect class="w-40" aria-label="Category" bind:value={category}><option value="">Every category</option>{#each data.categories as c (c.name)}<option value={c.name}>{c.name} ({c.count})</option>{/each}</NativeSelect>
   {/if}
   <label class="relative min-w-0 flex-1 basis-48 sm:w-64 sm:flex-none">
    <Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/>
    <Input class="pl-8" type="search" placeholder="Search files and folders" aria-label="Search files and folders" bind:value={q}/>
   </label>
  </div>
 </div>

 {#if failed}
  <div class="grid justify-items-center gap-2 rounded-lg border py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={() => load()}>Try again</Button></div>
 {:else if loading}
  <p class="label py-12 text-center">Loading storage…</p>
 {:else if !data.items.length}
  <div class="grid justify-items-center gap-2 rounded-lg border border-dashed px-4 py-14 text-center">
   <HardDrive class="text-muted-foreground size-8"/>
   <p class="font-medium">{anywhere ? taken === 'new' && !q && !category ? 'Nothing new' : 'Nothing matches' : 'No files or folders here yet'}</p>
   {#if !anywhere}<p class="label">{data.canAdd ? 'Upload files, photos, videos or CAD designs, or create a folder to organize them.' : 'What is shared with you shows here.'}</p>{/if}
  </div>
 {:else}
  <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
   {#each data.items as item (item.id)}
    {@const s = item.specs}
    <article class="flex min-w-0 flex-col gap-3 rounded-lg border p-3">
     {#if s?.images?.length}<button type="button" class="relative block overflow-hidden rounded-md border" aria-label={`Pictures of ${item.name}`} onclick={() => viewImages(s.images!, 0, item.name)}><img src={imageSrc(s.images[0], true)} alt="" loading="lazy" decoding="async" class="aspect-[4/3] w-full object-cover"/>{#if s.images.length > 1}<Badge variant="secondary" class="absolute right-2 bottom-2">{s.images.length} pictures</Badge>{/if}</button>{/if}
     <div class="flex items-start gap-2.5">
      {#if item.type === 'folder'}
       <button type="button" aria-label={`Open ${item.name}`} class="grid size-10 shrink-0 place-items-center rounded-md bg-muted hover:bg-muted/80" onclick={() => openFolder(item.id)}><Folder class="size-5"/></button>
      {:else}
       <button type="button" aria-label={`Open ${item.name}`} class="grid size-10 shrink-0 place-items-center overflow-hidden rounded-md bg-muted hover:bg-muted/80" onclick={() => openPreview(item)}>
        {#if isImage(item.mime) && item.hasThumb && item.canDownload && !item.oneTime}<img src={fileUrl(item, { inline: true, quality: 'low' })} alt="" loading="lazy" decoding="async" class="size-full object-cover"/>
        {:else if isVideo(item.mime)}<Film class="size-5"/>
        {:else if s}<FileBox class="size-5"/>
        {:else}<FileIcon class="size-5"/>{/if}
       </button>
      {/if}
      <div class="min-w-0 flex-1">
       <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" title={item.name} translate="no" onclick={() => item.type === 'folder' ? openFolder(item.id) : openPreview(item)}>{item.name}</button>
       <p class="label truncate">{item.type === 'folder' ? 'Folder' : bytes(item.size)} · {dateLabel(item.updatedAt)}{item.createdByName ? ` · ${item.createdByName}` : ''}</p>
       {#if s}<p class="label truncate">{[s.code, s.category, s.weightMg ? grams(s.weightMg) : '', sizeText(s), stonesTotal(s)].filter(Boolean).join(' · ')}</p>{/if}
       <div class="mt-1 flex flex-wrap gap-1 empty:hidden">{#if s}<Badge variant={item.downloadedAt ? 'outline' : 'default'} title={item.downloadedAt ? `${item.downloadedBy} · ${dateLabel(item.downloadedAt)}` : undefined}>{item.downloadedAt ? 'Downloaded' : 'New'}</Badge>{/if}{#if item.private}<Badge variant="outline"><Lock/>Private</Badge>{/if}{#if item.shareToken}<Badge variant="outline">{item.shareOnce ? 'One-time link' : 'Shared link'}</Badge>{/if}{#if item.access?.length}<Badge variant="outline">{item.access.length} {item.access.length === 1 ? 'person' : 'people'}</Badge>{/if}{#if item.oneTime}<Badge variant="secondary">Download once</Badge>{/if}</div>
      </div>
      {#if item.canChange || data.canManage}<DropdownMenu.Root>
       <DropdownMenu.Trigger class="hover:bg-muted -mt-1 -mr-1 grid size-8 shrink-0 place-items-center rounded-md pointer-coarse:size-11" aria-label={`More for ${item.name}`}><Ellipsis class="size-4"/></DropdownMenu.Trigger>
       <DropdownMenu.Content align="end" class="min-w-48">
        {#if data.canManage}<DropdownMenu.Item class="justify-start" onSelect={() => allowing = item}><UserRoundCheck/>Who can see it</DropdownMenu.Item>{/if}
        {#if item.canChange}
         {#if item.type === 'file'}<DropdownMenu.Item class="justify-start" onSelect={() => detailing = item}><Tags/>Details</DropdownMenu.Item>
          {#if s}<DropdownMenu.Item class="justify-start" onSelect={() => designPDF(item)}><FileText/>PDF of pictures and details</DropdownMenu.Item>{/if}
          <DropdownMenu.Item class="justify-start" onSelect={() => { replacing = item; replaceInput?.click(); }}><RefreshCw/>Put a new file in its place</DropdownMenu.Item>{/if}
         {#if s && item.downloadedAt}<DropdownMenu.Item class="justify-start" onSelect={() => run(() => api(`/storage/${item.id}`, 'PATCH', { fresh: true }))}><RotateCcw/>Back to new</DropdownMenu.Item>{/if}
         {#if item.canDownload && !item.oneTime}<DropdownMenu.Item class="justify-start" onSelect={() => { shareOnce = !!item.shareOnce; sharing = item; }}><Share2/>Share link</DropdownMenu.Item>{/if}
         <DropdownMenu.Item class="justify-start" onSelect={() => { renaming = item; renameText = item.name; }}><Pencil/>Rename</DropdownMenu.Item>
         <DropdownMenu.Separator/>
         <DropdownMenu.Item class="justify-start" variant="destructive" onSelect={() => deleting = item}><Trash2/>Delete</DropdownMenu.Item>
        {/if}
       </DropdownMenu.Content>
      </DropdownMenu.Root>{/if}
     </div>
     {#if item.type === 'file'}<div class="mt-auto flex gap-1.5 border-t pt-2">
      <Button variant="ghost" size="sm" class="flex-1" onclick={() => openPreview(item)}><Eye data-icon="inline-start"/>Open</Button>
      {#if item.canDownload}<Button variant={s && !item.downloadedAt && !item.canChange ? 'default' : 'outline'} size="sm" class="flex-1" onclick={() => take(item)}><Download data-icon="inline-start"/>Download</Button>{/if}
     </div>{/if}
    </article>
   {/each}
  </div>
 {/if}
</div>

{#if detailing}<StorageDetails {store} item={detailing === 'new' ? null : detailing} parentId={anywhere ? '' : parentId} categories={data.categories.map(c => c.name)} onclose={() => detailing = null} onsaved={() => void load()}/>{/if}
{#if allowing}<StorageAccess item={allowing} onclose={() => allowing = null} onsaved={() => void load()}/>{/if}

<Dialog.Root open={folderOpen} onOpenChange={o => folderOpen = o}>
 <Dialog.Content class="sm:max-w-sm">
  <Dialog.Header><Dialog.Title>New folder</Dialog.Title></Dialog.Header>
  <form class="grid gap-3" onsubmit={makeFolder}>
   <Input bind:value={folderName} placeholder="Folder name" aria-label="Folder name" required maxlength={120}/>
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
   <Input bind:value={renameText} aria-label="Name" required maxlength={200}/>
   <div class="flex justify-end gap-2">
    <Button type="button" variant="outline" onclick={() => renaming = null}>Cancel</Button>
    <Button type="submit" disabled={busy || !renameText.trim()}>Save</Button>
   </div>
  </form>
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={!!deleting} onOpenChange={o => { if (!o) deleting = null; }}>
 <Dialog.Content class="sm:max-w-md">
  <Dialog.Header><Dialog.Title class="break-words">Delete {deleting?.name}?</Dialog.Title><Dialog.Description>{deleting?.type === 'folder' ? 'The folder and everything in it are removed from the server for good.' : 'The file is removed from the server for good.'}</Dialog.Description></Dialog.Header>
  <div class="flex justify-end gap-2"><Button variant="outline" onclick={() => deleting = null}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={remove}>Delete</Button></div>
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={!!sharing} onOpenChange={o => { if (!o) sharing = null; }}>
 <Dialog.Content class="sm:max-w-md">
  {#if sharing}
   {@const s = sharing}
   <Dialog.Header>
    <Dialog.Title class="break-words">Share {s.name}</Dialog.Title>
    <Dialog.Description>{s.shareToken && s.shareOnce ? 'The first person to open this link downloads it, and then the link ends.' : `Anyone with this link can view and download ${s.type === 'folder' ? 'the files in this folder' : 'this file'}.`}</Dialog.Description>
   </Dialog.Header>
   <div class="grid gap-3">
    {#if s.shareToken}
     <div class="flex gap-2">
      <Input readonly aria-label="Share link" value={shareUrl(s.shareToken)}/>
      <Button variant="outline" onclick={() => copyLink(s.shareToken!)}><Copy data-icon="inline-start"/>Copy</Button>
     </div>
     <div class="flex justify-between">
      <Button variant="destructive" size="sm" disabled={busy} onclick={() => share(s, false)}>Turn off sharing</Button>
      <Button variant="outline" size="sm" onclick={() => sharing = null}>Done</Button>
     </div>
    {:else}
     {#if s.type === 'file'}<SettingToggle bind:checked={shareOnce} hint="The link ends after the first download.">One-time download</SettingToggle>{/if}
     <Button disabled={busy} onclick={() => share(s, true)}><Share2 data-icon="inline-start"/>Create share link</Button>
    {/if}
   </div>
  {/if}
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={!!preview} onOpenChange={o => { if (!o) { preview = null; previewToken++; } }}>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">
  {#if preview}
   {@const p = preview}
   {@const s = p.specs}
   <Dialog.Header>
    <Dialog.Title class="break-words" translate="no">{p.name}</Dialog.Title>
    <Dialog.Description>{bytes(p.size)} · {p.mime || 'File'}</Dialog.Description>
   </Dialog.Header>
   <div class="grid gap-3">
    {#if !p.canDownload}
     <p class="label rounded-md border border-dashed py-6 text-center">You can see this file’s details; its download is not open to you.</p>
    {:else if p.oneTime}
     <p class="label rounded-md border border-dashed py-6 text-center">You can download this file once.</p>
    {:else if isImage(p.mime)}
     <img src={fileUrl(p, { inline: true, quality: imageQuality === 'low' && p.hasThumb ? 'low' : undefined })} alt={p.name} class="max-h-[70vh] w-full rounded-md object-contain bg-muted/40"/>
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
       <video src={fileUrl(p, { inline: true, quality: videoQuality, chunk: videoChunk })} controls class="max-h-[70vh] w-full rounded-md bg-black"><track kind="captions"/></video>
      {/key}
     {/if}
     <div class="flex flex-wrap items-center gap-1.5 text-xs">
      <span class="label">Quality (auto by internet{measuredMbps !== null ? ` · ${measuredMbps} Mbps` : ''}):</span>
      {#each (p.qualities ?? ['original']) as q (q)}
       <Button size="sm" variant={videoQuality === q ? 'default' : 'outline'} class="capitalize" onclick={() => videoQuality = q as VideoQuality}>{q}</Button>
      {/each}
     </div>
    {:else if isAudio(p.mime)}
     <audio src={fileUrl(p, { inline: true })} controls class="w-full"></audio>
    {:else if isPdf(p.mime)}
     <iframe src={fileUrl(p, { inline: true })} title={p.name} class="h-[70vh] w-full rounded-md border"></iframe>
    {:else if !s}
     <p class="label py-8 text-center">Preview is not available for this file type.</p>
    {/if}
    {#if s}
     <div class="grid gap-3 rounded-md border p-3 text-sm">
      {#if s.images?.length}<div class="flex flex-wrap gap-2">{#each s.images as id, i (id)}<button type="button" class="size-20 overflow-hidden rounded-md border" aria-label={`Picture ${i + 1} full size`} onclick={() => viewImages(s.images!, i, p.name)}><img src={imageSrc(id, true)} alt="" loading="lazy" class="size-full object-cover"/></button>{/each}</div>{/if}
      <p>{[s.code, s.category, s.weightMg ? grams(s.weightMg) : '', sizeText(s)].filter(Boolean).join(' · ')}</p>
      {#if s.stones?.length}<div><p class="font-medium">{stonesTotal(s)}</p><ul class="label">{#each stonesText(s) as t, i (i)}<li>{t}</li>{/each}</ul></div>{/if}
      {#if s.notes}<p class="whitespace-pre-line">{s.notes}</p>{/if}
      {#if p.downloadedAt}<p class="label">Downloaded by {p.downloadedBy} · {dateLabel(p.downloadedAt)}</p>{/if}
     </div>
    {/if}
    {#if s || p.canDownload}<div class="flex flex-wrap justify-end gap-2">{#if s}<Button variant="outline" title="A PDF sheet of its pictures and details" onclick={() => designPDF(p)}><FileText data-icon="inline-start"/>PDF</Button>{/if}{#if p.canDownload}<Button variant="outline" onclick={() => { take(p); if (p.oneTime) preview = null; }}><Download data-icon="inline-start"/>{p.oneTime ? 'Download once' : 'Download'}</Button>{/if}</div>{/if}
   </div>
  {/if}
 </Dialog.Content>
</Dialog.Root>
