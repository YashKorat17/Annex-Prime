<script lang="ts">
 import { untrack } from 'svelte';
 import { Download, Ellipsis, Eye, File as FileIcon, FileBox, FilePlus2, FileText, Film, Folder, FolderPlus, HardDrive, Lock, Pencil, RefreshCw, RotateCcw, Search, Share2, Tags, Trash2, Upload, UserRoundCheck } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Badge } from '$lib/components/ui/badge';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Progress } from '$lib/components/ui/progress';
 import StorageAccess from './StorageAccess.svelte';
 import StorageDetails from './StorageDetails.svelte';
 import StoragePreview from './StoragePreview.svelte';
 import StorageShare from './StorageShare.svelte';
 import UploadBar from './UploadBar.svelte';
 import UploadFiles from './UploadFiles.svelte';
 import { api, type Reply } from '$lib/api';
 import { droparea, type Dropped } from '$lib/dropfiles';
 import { download, fileUrl, openLinks, sizeText, stonesTotal, type StorageItem, type StorageList } from '$lib/storage';
 import { Uploads, type UploadPlan } from '$lib/uploads.svelte';
 import { viewImages } from '$lib/imageview.svelte';
 import { bytes, dateLabel, grams, imageSrc } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The company's files and folders, the CAD Designer's folder among them (CadDesigner.svelte shows it as designs): what a file is in
 // (category, weight, stones, pictures) shows on it. What a person may do comes with each item, so a button they may not use is
 // not there; the API checks every one of them again.
 let {store}:{store:WorkspaceStore}=$props();
 let parentId = $state('');
 let q = $state('');
 let category = $state('');
 // '' every file, done: those somebody who only downloads has taken.
 let taken = $state<''|'done'>('');
 let data = $state<StorageList>({ items: [], breadcrumbs: [], usedBytes: 0, limitBytes: 200 << 20, unlimited: false, categories: [], waiting: 0, canAdd: false, canManage: false });
 let loading = $state(true);
 let failed = $state('');
 let busy = $state(false);
 let folderOpen = $state(false);
 let folderName = $state('');
 let renaming = $state<StorageItem | null>(null);
 let renameText = $state('');
 let sharing = $state<StorageItem | null>(null);
 let deleting = $state<StorageItem | null>(null);
 let detailing = $state<StorageItem | 'new' | null>(null);
 let allowing = $state<StorageItem | null>(null);
 let preview = $state<StorageItem | null>(null);
 let replaceInput = $state<HTMLInputElement | null>(null);
 let replacing: StorageItem | null = null;

 const pct = $derived(data.unlimited || data.limitBytes <= 0 ? 0 : Math.min(100, Math.round((data.usedBytes / data.limitBytes) * 100)));
 const anywhere = $derived(!!(q.trim() || category || taken));
 const isImage = (m?: string) => !!m?.startsWith('image/');
 const isVideo = (m?: string) => !!m?.startsWith('video/');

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
 // A one-time download is used up once it starts, and a design is marked downloaded: the list says so a moment later.
 // A design's PDF sheet: its pictures and details, made in the browser (designpdf.ts).
 async function designPDF(item: StorageItem) { try { const { exportDesignPDF } = await import('$lib/designpdf'); await exportDesignPDF(item, store.company.name); } catch (e) { toast.error((e as Error).message); } }
 function take(item: StorageItem) { download(item); if (item.oneTime || item.specs) setTimeout(() => void load(), 1500); }

 // ----- uploads -----
 const uploads = new Uploads();
 // sending: the files dropped or chosen and the folder they were dropped on, for the upload window to ask the rest.
 let sending = $state.raw<{ files: Dropped[]; folder: string } | null>(null);
 let over = $state(false);
 let overFolder = $state('');
 const here = $derived(anywhere ? '' : parentId);
 function drop(files: Dropped[], to = here) { if (!uploads.now && !sending && !detailing) sending = { files, folder: to }; }
 // The files go up while the page can be used, then the page goes to where they are. A CAD design among them has its picture drawn.
 async function upload(plan: UploadPlan) {
  sending = null;
  const { good, folder } = await uploads.carry(plan, data);
  if (good.length) goTo(folder); else void load();
  if (await uploads.draw(store, good.filter(g => g.item.specs))) void load();
 }
 function goTo(id: string) { if (anywhere || id !== parentId) openFolder(id); void load(); }
 async function replaceFile(e: Event & { currentTarget: HTMLInputElement }) {
  const files = [...(e.currentTarget.files ?? [])], on = replacing;
  e.currentTarget.value = ''; replacing = null;
  if (!files.length || !on) return;
  busy = true;
  const good = await uploads.send(files, { replace: on.id }, data);
  busy = false;
  await load();
  if (await uploads.draw(store, good.filter(g => g.item.specs))) void load();
 }

</script>

<div class="relative grid gap-4" {@attach droparea(files => { if (data.canAdd) drop(files); }, on => over = on && data.canAdd)}>
 {#if over}<div class="border-foreground pointer-events-none fixed inset-4 z-40 grid place-items-center rounded-xl border-2 border-dashed bg-white/85"><p class="flex items-center gap-2 text-lg font-medium"><Upload class="size-6"/>Drop to upload</p></div>{/if}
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
   <Button size="sm" disabled={busy} onclick={() => drop([])}><Upload data-icon="inline-start"/>Upload files</Button>
  </div>{/if}
  <input bind:this={replaceInput} type="file" class="hidden" aria-hidden="true" tabindex="-1" onchange={replaceFile}/>
  {#if !data.unlimited}<Progress value={pct} class="w-full"/>{/if}
 </div>

 <UploadBar {uploads} canManage={data.canManage} onchanged={() => void load()}/>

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
    <Tabs.Root bind:value={taken}><Tabs.List><Tabs.Trigger value="">All</Tabs.Trigger><Tabs.Trigger value="done">Downloaded</Tabs.Trigger></Tabs.List></Tabs.Root>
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
   <p class="font-medium">{anywhere ? 'Nothing matches' : 'No files or folders here yet'}</p>
   {#if !anywhere}<p class="label">{data.canAdd ? 'Drop files or folders here, or use Upload files.' : 'What is shared with you shows here.'}</p>{/if}
  </div>
 {:else}
  <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
   {#each data.items as item (item.id)}
    {const s = $derived(item.specs)}
    <article {@attach droparea(files => { if (item.type === 'folder' && item.canChange) drop(files, item.id); else if (data.canAdd) drop(files); }, on => { if (on && item.type === 'folder' && item.canChange) overFolder = item.id; else if (overFolder === item.id) overFolder = ''; })} class={['flex min-w-0 flex-col gap-3 rounded-lg border p-3', overFolder === item.id && 'border-foreground ring-1 ring-foreground']}>
     {#if s?.images?.length}<button type="button" class="relative block overflow-hidden rounded-md border" aria-label={`Pictures of ${item.name}`} onclick={() => viewImages(s.images!, 0, item.name)}><img src={imageSrc(s.images[0], true)} alt="" loading="lazy" decoding="async" class="aspect-[4/3] w-full object-cover"/>{#if s.images.length > 1}<Badge variant="secondary" class="absolute right-2 bottom-2">{s.images.length} pictures</Badge>{/if}</button>{/if}
     <div class="flex items-start gap-2.5">
      {#if item.type === 'folder'}
       <button type="button" aria-label={`Open ${item.name}`} class="grid size-10 shrink-0 place-items-center rounded-md bg-muted hover:bg-muted/80" onclick={() => openFolder(item.id)}><Folder class="size-5"/></button>
      {:else}
       <button type="button" aria-label={`Open ${item.name}`} class="grid size-10 shrink-0 place-items-center overflow-hidden rounded-md bg-muted hover:bg-muted/80" onclick={() => preview = item}>
        {#if isImage(item.mime) && item.hasThumb && item.canDownload && !item.oneTime}<img src={fileUrl(item, { inline: true, quality: 'low' })} alt="" loading="lazy" decoding="async" class="size-full object-cover"/>
        {:else if isVideo(item.mime)}<Film class="size-5"/>
        {:else if s}<FileBox class="size-5"/>
        {:else}<FileIcon class="size-5"/>{/if}
       </button>
      {/if}
      <div class="min-w-0 flex-1">
       <button type="button" class="block max-w-full truncate text-left font-medium hover:underline" title={item.name} translate="no" onclick={() => { if (item.type === 'folder') openFolder(item.id); else preview = item; }}>{item.name}</button>
       <p class="label truncate">{item.type === 'folder' ? 'Folder' : bytes(item.size)} · {dateLabel(item.updatedAt)}{item.createdByName ? ` · ${item.createdByName}` : ''}</p>
       {#if s}<p class="label truncate">{[s.code, s.category, s.weightMg ? grams(s.weightMg) : '', sizeText(s), stonesTotal(s)].filter(Boolean).join(' · ')}</p>{/if}
       <div class="mt-1 flex flex-wrap gap-1 empty:hidden">{#if item.downloadedAt}<Badge variant="outline" title={`${item.downloadedBy} · ${dateLabel(item.downloadedAt)}`}>Downloaded</Badge>{/if}{#if item.private}<Badge variant="outline"><Lock/>Private</Badge>{/if}{#if openLinks(item)}<Badge variant="outline">{openLinks(item)} {openLinks(item) === 1 ? 'link' : 'links'}</Badge>{/if}{#if item.access?.length}<Badge variant="outline">{item.access.length} {item.access.length === 1 ? 'person' : 'people'}</Badge>{/if}{#if item.oneTime}<Badge variant="secondary">Download once</Badge>{/if}</div>
      </div>
      {#if item.canChange || data.canManage}<DropdownMenu.Root>
       <DropdownMenu.Trigger class="hover:bg-muted -mt-1 -mr-1 grid size-8 shrink-0 place-items-center rounded-md pointer-coarse:size-11" aria-label={`More for ${item.name}`}><Ellipsis class="size-4"/></DropdownMenu.Trigger>
       <DropdownMenu.Content align="end" class="min-w-48">
        {#if data.canManage}<DropdownMenu.Item class="justify-start" onSelect={() => allowing = item}><UserRoundCheck/>Who can see it</DropdownMenu.Item>{/if}
        {#if item.canChange}
         {#if item.type === 'file'}<DropdownMenu.Item class="justify-start" onSelect={() => detailing = item}><Tags/>Details</DropdownMenu.Item>
          {#if s}<DropdownMenu.Item class="justify-start" onSelect={() => designPDF(item)}><FileText/>PDF of pictures and details</DropdownMenu.Item>{/if}
          <DropdownMenu.Item class="justify-start" onSelect={() => { replacing = item; replaceInput?.click(); }}><RefreshCw/>Put a new file in its place</DropdownMenu.Item>{/if}
         {#if s && item.downloadedAt}<DropdownMenu.Item class="justify-start" onSelect={() => run(() => api(`/storage/${item.id}`, 'PATCH', { fresh: true }))}><RotateCcw/>Take off “Downloaded”</DropdownMenu.Item>{/if}
         {#if item.canDownload && !item.oneTime}<DropdownMenu.Item class="justify-start" onSelect={() => sharing = item}><Share2/>Links</DropdownMenu.Item>{/if}
         <DropdownMenu.Item class="justify-start" onSelect={() => { renaming = item; renameText = item.name; }}><Pencil/>Rename</DropdownMenu.Item>
         {#if !item.cad}<DropdownMenu.Separator/>
         <DropdownMenu.Item class="justify-start" variant="destructive" onSelect={() => deleting = item}><Trash2/>Delete</DropdownMenu.Item>{/if}
        {/if}
       </DropdownMenu.Content>
      </DropdownMenu.Root>{/if}
     </div>
     {#if item.type === 'file'}<div class="mt-auto flex gap-1.5 border-t pt-2">
      <Button variant="ghost" size="sm" class="flex-1" onclick={() => preview = item}><Eye data-icon="inline-start"/>Open</Button>
      {#if item.canDownload}<Button variant="outline" size="sm" class="flex-1" onclick={() => take(item)}><Download data-icon="inline-start"/>Download</Button>{/if}
     </div>{/if}
    </article>
   {/each}
  </div>
 {/if}
</div>

{#if detailing}<StorageDetails {store} item={detailing === 'new' ? null : detailing} parentId={here} boss={data.canManage} categories={data.categories} onclose={() => detailing = null} onsaved={to => { if (to === undefined) void load(); else goTo(to); }}/>{/if}
{#if sending}<UploadFiles files={sending.files} folder={sending.folder} boss={data.canManage} onclose={() => sending = null} onsend={plan => void upload(plan)}/>{/if}
{#if sharing}<StorageShare item={sharing} onclose={() => sharing = null} onsaved={() => void load()}/>{/if}
{#if preview}<StoragePreview item={preview} business={store.company.name} ontake={take} onfresh={it => data = { ...data, items: data.items.map(x => x.id === it.id ? it : x) }} onclose={() => preview = null}/>{/if}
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
