<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowLeft, ChevronDown, ChevronRight, CloudDownload, Download, Eye, FilePlus2, FileText, Folder, FolderInput, FolderOpen, FolderPlus, HardDrive, ListChecks, Pencil, Plus, RefreshCw, RotateCcw, Search, Share2, Tags, Trash2, Upload, UserRoundCheck, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button, buttonVariants } from '$lib/components/ui/button';
 import { go, pageMemory, route } from '$lib/router.svelte';
 import { heldFor } from '$lib/held';
 import { Input } from '$lib/components/ui/input';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as Empty from '$lib/components/ui/empty';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Progress } from '$lib/components/ui/progress';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { Toggle } from '$lib/components/ui/toggle';
 import CadGive from './CadGive.svelte';
 import DropHint from './DropHint.svelte';
 import FileGlyph from './FileGlyph.svelte';
 import FileMarks from './FileMarks.svelte';
 import FileViewMenu from './FileViewMenu.svelte';
 import FolderCard from './FolderCard.svelte';
 import ItemMenu from './ItemMenu.svelte';
 import MoveTo from './MoveTo.svelte';
 import PickBar from './PickBar.svelte';
 import StorageAccess from './StorageAccess.svelte';
 import StorageDetails from './StorageDetails.svelte';
 import StoragePreview from './StoragePreview.svelte';
 import StorageShare from './StorageShare.svelte';
 import TableMenu from './TableMenu.svelte';
 import UploadBar from './UploadBar.svelte';
 import UploadFiles from './UploadFiles.svelte';
 import { api, type Reply } from '$lib/api';
 import { droparea, tilearea, type Dropped } from '$lib/dropfiles';
 import { FilePicks, many } from '$lib/filepicks.svelte';
 import { byName, FileView, largest } from '$lib/fileview.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import { designCode, download, downloadAll, fileType, shortName, sizeText, stonesTotal, tilePicture, type StorageItem, type StorageList } from '$lib/storage';
 import { Uploads, type UploadPlan } from '$lib/uploads.svelte';
 import { bytes, dateLabel, grams } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { downloading } from '$lib/waiting.svelte';
 // The company's files and folders, the CAD Designer's folder among them (CadDesigner.svelte shows it as designs): what a file is in
 // (category, weight, stones, pictures) shows on it. What a person may do comes with each item, so a button they may not use is
 // not there; the API checks every one of them again. The files stand in a list, as in a computer's own folders, or as tiles with their
 // pictures; the "…" of each and a right-click on it (a long press on a phone) hold the same choices. Several are ticked and dragged into
 // a folder together (filepicks.svelte.ts), and what is dragged in from the computer onto a folder goes up into it at once.
 let {store}:{store:WorkspaceStore}=$props();
 // The folder open now is in the address (/storage?folder=<id>), so Back goes from a folder to the one it was opened from.
 const parentId = $derived(route.query.get('folder') ?? '');
 // Come back to, a folder stands as it was left: what was searched for and picked in it, with the list read last while it is asked
 // for again.
 type Kept = { q: string; category: string; taken: ''|'done'; limit: number };
 let memory = pageMemory<Kept>('storage');
 const was = memory.was, held = untrack(() => heldFor(store));
 let q = $state(was?.q ?? '');
 let category = $state(was?.category ?? '');
 // '' every file, done: those somebody who only downloads has taken.
 let taken = $state<''|'done'>(was?.taken ?? '');
 let data = $state.raw<StorageList>(untrack(() => held.get<StorageList>(`storage?${asks()}`)) ?? { items: [], breadcrumbs: [], usedBytes: 0, limitBytes: 200 << 20, unlimited: false, categories: [], waiting: 0, canAdd: false, canManage: false });
 let loading = $state(untrack(() => !held.get(`storage?${asks()}`)));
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
 let moving = $state.raw<StorageItem[] | null>(null);
 let giving = $state.raw<StorageItem[] | null>(null);
 let clearing = $state(false);
 // Whether the person adds files at Home, in no folder: what tells whether something may be dragged there from inside one.
 let homeAdd = $state(false);
 let replaceInput = $state<HTMLInputElement | null>(null);
 let replacing: StorageItem | null = null;

 const pct = $derived(data.unlimited || data.limitBytes <= 0 ? 0 : Math.min(100, Math.round((data.usedBytes / data.limitBytes) * 100)));
 const anywhere = $derived(!!(q.trim() || category || taken));
 // Little room left is said before an upload is refused for it.
 const tight = $derived(!data.unlimited && pct >= 90);

 // ----- the order they stand in -----
 // Chosen on this device. Folders go first; the downloaded ones come as they were taken, the last first.
 const orders = [['name', 'Name'], ['new', 'Last changed first'], ['size', 'Largest first']] as const;
 const view = new FileView('storage', 'list', orders);
 const inOrder = (list: StorageItem[]) => taken ? list : list.toSorted(view.sort === 'new' ? largest(i => new Date(i.updatedAt).getTime()) : view.sort === 'size' ? largest(i => i.size) : byName);
 const folders = $derived(inOrder(data.items.filter(i => i.type === 'folder')));
 const files = $derived(inOrder(data.items.filter(i => i.type === 'file')));
 const order = $derived([...folders, ...files]);
 // So many are drawn at once; the rest wait for "Show more", as a folder may hold two thousand.
 let limit = $state(was?.limit ?? 100);
 let listed = untrack(() => asks().toString());
 $effect(() => { const now = asks().toString(); if (now !== listed) { listed = now; limit = 100; } });
 // Another entry of the history on this same page: a folder opened, or gone back to.
 $effect(() => { void route.key; untrack(() => { memory = pageMemory<Kept>('storage'); const w = memory.was; if (!w) return; q = w.q ?? ''; category = w.category ?? ''; taken = w.taken ?? ''; listed = asks().toString(); limit = w.limit ?? 100; }); });
 $effect(() => { void route.key; const now = { q, category, taken, limit }; untrack(() => memory.keep(now)); });
 const shown = $derived(order.slice(0, limit));
 const open = (item: StorageItem) => { if (item.type === 'folder') openFolder(item.id); else preview = item; };
 const picks = new FilePicks(() => shown, open, () => load());
 const chosenFiles = $derived(picks.chosen.filter(i => i.type === 'file' && i.canDownload));
 const mayMove = $derived(!!picks.chosen.length && picks.chosen.every(i => i.canChange && !i.cad));
 // As tiles the folders are a row of small ones over the files, which have pictures to show.
 const shownFolders = $derived(folders.slice(0, limit));
 const shownFiles = $derived(shown.slice(shownFolders.length));
 const title = $derived(!anywhere ? data.breadcrumbs.at(-1)?.name ?? 'All files' : q.trim() ? 'Search results' : category || 'Downloaded');
 const holds = $derived([folders.length ? many(folders.length, 'folder') : '', files.length ? many(files.length, 'file') : ''].filter(Boolean).join(' · '));

 // ----- the list -----
 // What the list is asked for: the folder, or a search through all of them.
 function asks() { return new URLSearchParams({ ...(parentId && !(q.trim() || category || taken) ? { parent: parentId } : {}), ...(q.trim() ? { q: q.trim() } : {}), ...(category ? { category } : {}), ...(taken ? { state: taken } : {}) }); }
 let asked = 0;
 async function load() {
  const n = ++asked;
  try {
   const p = asks();
   const r = await api<Reply<StorageList>>(`/storage?${p}`);
   held.set(`storage?${p}`, r.data);
   if (n === asked) { data = r.data; failed = ''; if (!p.has('parent')) homeAdd = r.data.canAdd; picks.refresh(r.data.items); }
  } catch (e) {
   if (n !== asked) return;
   // The folder went away, or was closed to this person: back to Home.
   if (parentId && (e as { status?: number }).status === 404) { go('/storage', true); return; }
   failed = (e as Error).message;
  } finally {
   if (n === asked) loading = false;
  }
 }
 // Another person or tab changed a file: the list reads again. Typing in the search waits a moment.
 $effect(() => { void store.changes.storage; const last = held.get<StorageList>(`storage?${asks()}`); if (last) untrack(() => { data = last; loading = false; }); const t = setTimeout(() => untrack(() => void load()), q ? 250 : 0); return () => clearTimeout(t); });
 function openFolder(id: string) { q = ''; category = ''; taken = ''; go(id ? `/storage?folder=${encodeURIComponent(id)}` : '/storage'); }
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
 async function designPDF(item: StorageItem) { try { await downloading(`design:${item.id}`, async () => (await import('$lib/designpdf')).exportDesignPDF(item, store.company.name), 'PDF'); } catch (e) { toast.error((e as Error).message); } }
 function take(item: StorageItem) { download(item); if (item.oneTime || item.specs) setTimeout(() => void load(), 1500); }

 // ----- what can be done with one -----
 function actions(item: StorageItem): MenuList {
  const file = item.type === 'file', mine = !!item.canChange;
  return [
   { label: 'Open', icon: file ? Eye : FolderOpen, run: () => open(item) },
   file && item.canDownload && { label: item.oneTime ? 'Download once' : 'Download', icon: Download, run: () => take(item) },
   { label: picks.picked.has(item.id) ? 'Untick' : 'Select', icon: ListChecks, run: () => picks.pick(item) },
   data.canManage && { label: 'Who can see it', icon: UserRoundCheck, run: () => allowing = item, separator: true },
   mine && item.canDownload && !item.oneTime && { label: 'Links', icon: Share2, run: () => sharing = item },
   file && mine && { label: 'Details', icon: Tags, run: () => detailing = item, separator: true },
   file && mine && !!item.specs && { label: 'PDF of pictures and details', icon: FileText, run: () => designPDF(item) },
   file && mine && { label: 'Put a new file in its place', icon: RefreshCw, run: () => { replacing = item; replaceInput?.click(); } },
   mine && !!item.specs && !!item.downloadedAt && { label: 'Take off “Downloaded”', icon: RotateCcw, run: () => run(() => api(`/storage/${item.id}`, 'PATCH', { fresh: true })) },
   mine && !item.cad && { label: 'Move to a folder', icon: FolderInput, run: () => moving = [item] },
   mine && { label: 'Rename', icon: Pencil, run: () => { renaming = item; renameText = item.name; } },
   mine && !item.cad && { label: 'Delete', icon: Trash2, danger: true, separator: true, run: () => deleting = item },
  ];
 }
 const tiles = 'grid grid-cols-2 gap-2.5 sm:grid-cols-[repeat(auto-fill,minmax(12.5rem,1fr))] sm:gap-3';
 // Right-clicking one of several that are ticked offers what the bar at the foot does with all of them.
 const together = (): MenuList => [
  data.canManage && { label: `Give access to ${many(picks.chosen.length)}`, icon: UserRoundCheck, run: () => giving = picks.chosen },
  mayMove && { label: `Move ${many(picks.chosen.length)} to a folder`, icon: FolderInput, run: () => moving = picks.chosen },
  !!chosenFiles.length && { label: 'Download', icon: Download, run: takeAll },
  { label: 'Untick all', icon: X, run: () => picks.stop(), separator: true },
  mayMove && { label: `Delete ${many(picks.chosen.length)}`, icon: Trash2, danger: true, run: () => clearing = true },
 ];
 const menu = (item: StorageItem) => picks.picked.has(item.id) && picks.chosen.length > 1 ? together() : actions(item);
 const takeAll = () => downloading('storage:many', async () => { picks.busy = true; await downloadAll(chosenFiles.slice(0, 20)); picks.busy = false; setTimeout(() => void load(), 1500); });
 // What a design is, in one line, for the files that carry details.
 const about = (item: StorageItem) => { const s = item.specs; return s ? [s.category, designCode(item), s.weightMg ? grams(s.weightMg) : '', sizeText(s), stonesTotal(s)].filter(Boolean).join(' · ') : ''; };
 // ----- dragging -----
 const mouse = matchMedia('(pointer: fine)').matches;
 const takes = (item: StorageItem) => item.type === 'folder' && !!item.canChange;
 // For a folder on the page, or one on the way up to it: what is held over it, and what is let go on it.
 const target = (id: string, name: string, mayGo: boolean) => tilearea(() => picks.lands(id, mayGo), () => void picks.move(picks.dragged, id, name), picks.hold(id, name));
 // Files from the computer: a folder takes them, and over a file they are for the page, as beside it.
 const landing = (item: StorageItem) => takes(item) ? droparea(f => dropInto(f, item), picks.hold(item.id, item.name)) : () => {};
 const carried = (i: StorageItem) => picks.dragged.some(d => d.id === i.id);
 const crumb = (id: string) => picks.over?.id === id ? 'bg-black text-white hover:bg-black hover:text-white' : picks.dragged.length ? 'border-foreground border-dashed' : 'text-muted-foreground';
 // The list's column of boxes to tick: there for a mouse at any time, for a finger once Select is pressed.
 const box = $derived(['w-9 p-0', !picks.on && 'pointer-coarse:hidden']);

 // ----- uploads -----
 const uploads = new Uploads();
 // sending: the files dropped or chosen and the folder they were dropped on, for the upload window to ask the rest.
 let sending = $state.raw<{ files: Dropped[]; folder: string } | null>(null);
 let over = $state(false);
 const here = $derived(anywhere ? '' : parentId);
 function drop(files: Dropped[], to = here) { if (!uploads.now && !sending && !detailing) sending = { files, folder: to }; }
 // Files let go on a folder, or inside an open one, have their place already: they go up at once, public unless the folder is private, and
 // the owner can still make them private in the bar that shows them (UploadBar). At Home, and in a search, the window asks where to.
 const openTo = $derived(!anywhere && data.canAdd ? data.breadcrumbs.at(-1) : undefined);
 function dropInto(files: Dropped[], to: StorageItem) {
  picks.over = null;
  if (anywhere) { drop(files, to.id); return; }
  if (uploads.now) { toast.error('Other files are on their way up. Drop these once they are there.'); return; }
  void upload({ files, folder: to.id, closed: !!to.private || data.breadcrumbs.some(b => b.private), hide: false }, true);
 }
 const dropped = (files: Dropped[]) => { if (openTo) dropInto(files, openTo); else if (data.canAdd) drop(files); };
 // The files go up while the page can be used, then the page goes to where they are. A CAD design among them has its picture drawn.
 // stay: they were dropped on a folder, and the page stays where it is, for the next ones.
 async function upload(plan: UploadPlan, stay = false) {
  sending = null;
  const { good, folder } = await uploads.carry(plan, data);
  if (good.length && !stay) goTo(folder); else void load();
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

{#snippet add(Icon: typeof Upload, label: string, what: string, go: () => unknown)}<DropdownMenu.Item class="justify-start gap-3 py-2" onSelect={() => void go()}><Icon class="text-muted-foreground"/><span class="grid"><span class="font-medium">{label}</span><span class="label">{what}</span></span></DropdownMenu.Item>{/snippet}
{#snippet thumb(item: StorageItem, style: string)}{const pic = $derived(tilePicture(item))}{#if pic}<img src={pic} alt="" loading="lazy" decoding="async" class={`bg-muted object-cover ${style}`}/>{:else}<span class={`bg-muted text-muted-foreground grid place-items-center ${style}`}><FileGlyph {item} class="size-1/2 max-h-9 max-w-9"/></span>{/if}{/snippet}

<div class="relative" {@attach droparea(dropped, on => over = on && data.canAdd)}>
 <DropHint {picks} files={over} into={openTo?.name}/>
 <div class="grid gap-4">
 <!-- Where one is: the folder's own name with the way back up over it, and how full the storage is. -->
 <div class="grid gap-1">
  {#if data.breadcrumbs.length && !anywhere}<nav class="-ml-2.5 flex min-w-0 flex-wrap items-center" aria-label="Folders above this one">
   <Button {@attach target('', 'All files', homeAdd)} variant="ghost" size="sm" class={crumb('')} onclick={() => openFolder('')}><ArrowLeft data-icon="inline-start"/>All files</Button>
   {#each data.breadcrumbs.slice(0, -1) as b (b.id)}<ChevronRight class="text-muted-foreground size-4 shrink-0"/><Button {@attach target(b.id, b.name, !!b.canChange)} variant="ghost" size="sm" class={['max-w-48', crumb(b.id)]} onclick={() => openFolder(b.id)}><span class="truncate" translate="no">{b.name}</span></Button>{/each}
  </nav>{/if}
  <div class="flex items-start justify-between gap-x-6 gap-y-3 max-sm:flex-wrap">
   <div class="grid min-w-0 flex-1 gap-1">
    <h2 class="truncate text-2xl font-semibold tracking-tight" translate={!anywhere && data.breadcrumbs.length || title === category ? 'no' : undefined}>{title}</h2>
    <div class="flex min-h-5 flex-wrap items-center gap-1.5">
     {#if anywhere}<span class="label">Looking in every folder</span><Button variant="link" size="xs" class="h-auto px-0 underline" onclick={() => openFolder(parentId)}>Show the folders</Button>
     {:else}<span class="label">{holds}</span>{/if}
    </div>
   </div>
   {#if !loading}<div class="grid content-center gap-1.5 max-sm:order-last max-sm:w-full sm:min-h-9 sm:w-52">
    <p class={['label flex justify-between gap-2 tabular-nums', data.unlimited && 'sm:justify-end', tight && 'text-destructive']}><span title={data.ownLimit?'Your own files, and the upload limit you were given on the Team page':undefined}>{data.ownLimit?'Yours: ':''}{bytes(data.usedBytes)} used</span>{#if !data.unlimited}<span>{tight ? `${bytes(Math.max(0, data.limitBytes - data.usedBytes))} left` : `of ${bytes(data.limitBytes)}`}</span>{/if}</p>
    {#if !data.unlimited}<Progress value={pct} aria-label="Storage used" class={tight ? '*:data-[slot=progress-indicator]:bg-destructive' : ''}/>{/if}
   </div>{/if}
   {#if data.canAdd}<DropdownMenu.Root>
    <DropdownMenu.Trigger class={buttonVariants({ class: 'shrink-0' })} disabled={busy}><Plus data-icon="inline-start"/>Add<ChevronDown data-icon="inline-end"/></DropdownMenu.Trigger>
    <DropdownMenu.Content align="end" class="w-72">
     {@render add(Upload, 'Upload files', 'Several files at once, or whole folders', () => drop([]))}
     {@render add(FilePlus2, 'Upload with details', 'One file, with its category, weight and pictures', () => detailing = 'new')}
     <DropdownMenu.Separator/>
     {@render add(FolderPlus, 'New folder', 'In the folder that is open', () => { folderName = ''; folderOpen = true; })}
    </DropdownMenu.Content>
   </DropdownMenu.Root>{/if}
  </div>
  <input bind:this={replaceInput} type="file" class="hidden" aria-hidden="true" tabindex="-1" onchange={replaceFile}/>
 </div>

 <UploadBar {uploads} canManage={data.canManage} onchanged={() => void load()}/>

 <div class="flex items-center gap-2 max-md:flex-wrap">
  <label class="relative min-w-0 flex-1">
   <Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/>
   <Input class="pl-8" type="search" placeholder="Search files and folders" aria-label="Search files and folders" bind:value={q}/>
  </label>
  <FileViewMenu {view} sorts={orders} fixed={taken ? 'Last downloaded first' : ''}/>
  {#if data.items.length || picks.on}<Button variant={picks.on ? 'default' : 'outline'} class="max-sm:size-10 max-sm:px-0" aria-pressed={picks.on} aria-label={picks.on ? 'Stop selecting' : 'Select'} title={picks.on ? 'Stop selecting' : 'Select several'} onclick={() => picks.on ? picks.stop() : picks.mode = true}><ListChecks/><span class="max-sm:hidden">{picks.on ? 'Done' : 'Select'}</span></Button>{/if}
  {#if data.categories.length || taken}<div class="flex items-center gap-2 max-md:order-last max-md:w-full">
   {#if data.categories.length}<NativeSelect class="w-full md:w-44" aria-label="Category" bind:value={category}><option value="">Every category</option>{#each data.categories as c (c.name)}<option value={c.name}>{c.name} ({c.count})</option>{/each}</NativeSelect>{/if}
   <Toggle variant="outline" class="shrink-0 aria-pressed:border-black aria-pressed:bg-black aria-pressed:text-white" title="Only what somebody has downloaded" bind:pressed={() => taken === 'done', v => taken = v ? 'done' : ''}><CloudDownload/>Downloaded</Toggle>
  </div>{/if}
 </div>

 {#if failed}
  <div class="grid justify-items-center gap-2 rounded-lg border py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={() => load()}>Try again</Button></div>
 {:else if loading}
  <div class="divide-y overflow-hidden rounded-lg border">{#each Array(7) as _, i (i)}<div class="flex items-center gap-3 px-3 py-2.5"><Skeleton class="size-9 rounded-md"/><div class="grid flex-1 gap-1.5"><Skeleton class="h-4 w-2/5"/><Skeleton class="h-3 w-1/4"/></div></div>{/each}</div>
 {:else if !data.items.length}
  <Empty.Root class="border py-14">
   <Empty.Header><Empty.Media variant="icon"><HardDrive/></Empty.Media>
    <Empty.Title>{anywhere ? 'Nothing matches' : 'No files or folders here yet'}</Empty.Title>
    {#if !anywhere}<Empty.Description>{data.canAdd ? 'Drop files or folders here, or use Upload files.' : 'What is shared with you shows here.'}</Empty.Description>{/if}</Empty.Header>
   {#if anywhere}<Button size="sm" variant="outline" onclick={() => openFolder(parentId)}>Show the folders</Button>{:else if data.canAdd}<Button size="sm" onclick={() => drop([])}><Upload data-icon="inline-start"/>Upload files</Button>{/if}
  </Empty.Root>
 {:else}
  <!-- Shift with a click ticks a range; without this the browser would mark the words between as text. -->
  <TableMenu rows={shown} {menu}><div role="presentation" onmousedown={e => { if (e.shiftKey) e.preventDefault(); }} ondragend={() => picks.drop()}>
  {#if view.layout === 'list'}
   <div class="overflow-hidden rounded-lg border bg-white"><table class="w-full text-left">
    <thead class="label max-md:hidden"><tr class="border-b"><th class={box}><span class="sr-only">Select</span></th><th class="py-2 pr-3 pl-2 font-medium">Name</th><th class="px-3 py-2 font-medium max-lg:hidden">Added by</th><th class="px-3 py-2 font-medium">Changed</th><th class="px-3 py-2 text-right font-medium">Size</th><th class="w-px"><span class="sr-only">Actions</span></th></tr></thead>
    <tbody>{#each shown as item, n (item.id)}
     {const on = $derived(picks.picked.has(item.id))}{const hot = $derived(picks.over?.id === item.id)}
     <!-- While something is dragged, a folder that could take it keeps its strength and the rest step back; the one held over turns black. -->
     <tr data-menu={n} draggable={mouse && !!item.canChange && !item.cad} ondragstart={e => picks.lift(e, item)} {@attach landing(item)} {@attach target(item.id, item.name, takes(item))} class={['border-b transition-colors last:border-0', hot ? 'bg-black text-white' : ['hover:bg-muted/50', on && 'bg-muted'], picks.dragged.length > 0 && !hot && (carried(item) || !picks.lands(item.id, takes(item))) && 'opacity-40']}>
      <td class={box}><label class="grid w-10 cursor-pointer place-items-center py-3 pl-2"><Checkbox checked={on} onCheckedChange={() => picks.pick(item)} aria-label={`Select ${item.name}`}/></label></td>
      <td class="w-full max-w-0 p-0"><button type="button" class="flex min-h-13 w-full min-w-0 items-center gap-3 py-2 pr-2 pl-2 text-left" title={item.name} onclick={e => picks.tap(e, item)}>
       {#if item.type === 'folder'}<span class={['grid size-9 shrink-0 place-items-center rounded-md', !hot && 'bg-muted']}>{#if hot}<FolderInput class="size-5"/>{:else}<Folder class="size-5"/>{/if}</span>{:else}{@render thumb(item, 'size-9 shrink-0 rounded-md')}{/if}
       <span class="min-w-0 flex-1">
        <span class="flex min-w-0 items-center gap-1.5"><span class="truncate font-medium" translate="no">{item.name}</span><span class="flex shrink-0 gap-1 empty:hidden max-sm:hidden"><FileMarks {item}/></span></span>
        {#if item.specs}<span class="label block truncate" translate="no">{about(item)}</span>{/if}
        <span class="label flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 md:hidden"><span class="truncate">{item.type === 'folder' ? dateLabel(item.updatedAt) : `${bytes(item.size)} · ${dateLabel(item.updatedAt)}`}</span><span class="flex gap-1 empty:hidden sm:hidden"><FileMarks {item}/></span></span>
       </span></button></td>
      <td class={[!hot && 'text-muted-foreground', 'max-w-40 truncate px-3 max-lg:hidden']} translate="no">{item.createdByName ?? ''}</td>
      <td class={[!hot && 'text-muted-foreground', 'px-3 whitespace-nowrap tabular-nums max-md:hidden']}>{dateLabel(item.updatedAt)}</td>
      <td class={[!hot && 'text-muted-foreground', 'px-3 text-right whitespace-nowrap tabular-nums max-md:hidden']}>{item.type === 'folder' ? '—' : bytes(item.size)}</td>
      <td class="w-px pr-2"><div class="flex items-center justify-end">{#if item.type === 'file' && item.canDownload}<Button variant="ghost" size="icon-sm" class="max-sm:hidden" aria-label={`Download ${item.name}`} title="Download" onclick={() => take(item)}><Download/></Button>{/if}<ItemMenu name={item.name} choices={() => menu(item)}/></div></td>
     </tr>{/each}</tbody></table></div>
  {:else}
   <div class="grid gap-4">
    {#if shownFolders.length}<div class={tiles}>{#each shownFolders as f, n (f.id)}<FolderCard folder={f} {picks} choices={() => menu(f)} free={picks.lands(f.id, takes(f))} data-menu={n} draggable={mouse && !!f.canChange && !f.cad} ondragstart={e => picks.lift(e, f)} {@attach landing(f)} {@attach target(f.id, f.name, takes(f))}/>{/each}</div>{/if}
    {#if shownFiles.length}<div class={tiles}>{#each shownFiles as item, n (item.id)}
     {const on = $derived(picks.picked.has(item.id))}
     <article data-menu={shownFolders.length + n} draggable={mouse && !!item.canChange} ondragstart={e => picks.lift(e, item)} class={['group/tile flex min-w-0 flex-col overflow-hidden rounded-lg border bg-white transition hover:shadow-md', on && 'border-foreground ring-1 ring-foreground', carried(item) && 'opacity-40']}>
      <div class="relative border-b">
       <button type="button" class="block w-full cursor-pointer" aria-label={picks.on ? `${on ? 'Untick' : 'Tick'} ${item.name}` : `Open ${item.name}`} aria-pressed={picks.on ? on : undefined} onclick={e => picks.tap(e, item)}>{@render thumb(item, 'aspect-[4/3] w-full')}</button>
       <label class={['absolute top-2 left-2 cursor-pointer place-items-center rounded bg-white p-1.5 shadow-sm', picks.on ? 'grid' : 'hidden pointer-fine:group-hover/tile:grid pointer-fine:group-focus-within/tile:grid']}><Checkbox checked={on} onCheckedChange={() => picks.pick(item)} aria-label={`Select ${item.name}`}/></label>
       <div class="pointer-events-none absolute bottom-2 left-2 flex max-w-[calc(100%-1rem)] flex-wrap items-center gap-1 *:pointer-events-auto">{#if fileType(item)}<span class="text-muted-foreground rounded bg-white/85 px-1.5 py-0.5 text-[11px] font-medium" translate="no">{fileType(item)}</span>{/if}<FileMarks {item} short/></div>
       <div class="absolute top-1.5 right-1.5"><ItemMenu name={item.name} class="bg-white/90 text-black shadow-sm hover:bg-white" choices={() => menu(item)}/></div>
      </div>
      <div class="flex min-w-0 flex-1 items-center gap-1 py-2 pr-1.5 pl-3">
       <div class="min-w-0 flex-1"><button type="button" class="block max-w-full truncate text-left font-medium hover:underline" title={item.name} translate="no" onclick={e => picks.tap(e, item)}>{shortName(item)}</button>
        <p class="label truncate">{bytes(item.size)} · {dateLabel(item.updatedAt)}</p></div>
       {#if item.canDownload}<Button variant="ghost" size="icon-sm" class="max-sm:hidden" aria-label={`Download ${item.name}`} title="Download" onclick={() => take(item)}><Download/></Button>{/if}
      </div>
     </article>{/each}</div>{/if}
   </div>
  {/if}
  </div></TableMenu>
  {#if order.length > limit}<Button variant="outline" class="justify-self-center" onclick={() => limit += 100}>Show more ({order.length - limit})</Button>{/if}
 {/if}
 </div>

 <PickBar {picks} items={data.items}>
  {#if data.canManage}<Button size="sm" disabled={busy || picks.busy} onclick={() => giving = picks.chosen}><UserRoundCheck data-icon="inline-start"/>Give access</Button>{/if}
  <Button size="sm" variant="outline" disabled={busy || picks.busy || !mayMove} onclick={() => moving = picks.chosen}><FolderInput data-icon="inline-start"/>Move to a folder</Button>
  <Button size="sm" variant="outline" disabled={busy || picks.busy || !chosenFiles.length} title={chosenFiles.length > 20 ? 'The first 20 of them' : undefined} onclick={() => void takeAll()}><Download data-icon="inline-start"/>Download{chosenFiles.length > 20 ? ' 20' : ''}</Button>
  <Button size="sm" variant="outline" class="text-destructive" disabled={busy || picks.busy || !mayMove} onclick={() => clearing = true}><Trash2 data-icon="inline-start"/>Delete</Button>
 </PickBar>
</div>

{#if detailing}<StorageDetails {store} item={detailing === 'new' ? null : detailing} parentId={here} boss={data.canManage} categories={data.categories} onclose={() => detailing = null} onsaved={to => { if (to === undefined) void load(); else goTo(to); }}/>{/if}
{#if sending}<UploadFiles files={sending.files} folder={sending.folder} boss={data.canManage} onclose={() => sending = null} onsend={plan => void upload(plan)}/>{/if}
{#if sharing}<StorageShare item={sharing} onclose={() => sharing = null} onsaved={() => void load()}/>{/if}
{#if preview}<StoragePreview item={preview} business={store.company.name} ontake={take} onfresh={it => data = { ...data, items: data.items.map(x => x.id === it.id ? it : x) }} onclose={() => preview = null}/>{/if}
{#if giving}<CadGive items={giving} onclose={() => giving = null} onsaved={() => void load()}/>{/if}
{#if moving}<MoveTo items={moving} cad={false} onclose={() => moving = null} onmove={(to, name) => { const list = moving ?? []; moving = null; void picks.move(list, to, name); }}/>{/if}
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

<Dialog.Root bind:open={clearing}>
 <Dialog.Content class="sm:max-w-md">
  <Dialog.Header><Dialog.Title>Delete {many(picks.chosen.length)}?</Dialog.Title><Dialog.Description>{picks.chosen.some(i => i.type === 'folder') ? 'The files and folders you ticked, with everything in those folders, are removed from the server for good.' : 'The files you ticked are removed from the server for good.'}</Dialog.Description></Dialog.Header>
  <div class="flex justify-end gap-2"><Button variant="outline" onclick={() => clearing = false}>Cancel</Button><Button variant="destructive" disabled={picks.busy} onclick={async () => { await picks.remove(picks.chosen); clearing = false; }}>Delete</Button></div>
 </Dialog.Content>
</Dialog.Root>
