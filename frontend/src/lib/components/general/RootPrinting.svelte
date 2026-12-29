<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Copy, Download, Trash2, Upload, Plus } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Badge } from '$lib/components/ui/badge';
 import { deleteDownload, megabytes, siteDownloads, uploadDownload, type SiteDownload } from '$lib/sitedata';
 import type { WorkspaceStore } from '$lib/workspace.svelte';

 let { store, locked }: { store?: WorkspaceStore; locked?: (e: unknown) => boolean } = $props();
 let list = $state<SiteDownload[] | null>(null);
 let loading = $state(true);
 let uploadFile = $state<File | null>(null);
 let uploadVersion = $state('');
 let uploading = $state(false);
 let uploadProgress = $state(0);
 let showForm = $state(false);

 async function load() {
  loading = true;
  try {
   list = await siteDownloads();
  } catch (e) {
   if (!locked?.(e)) toast.error((e as Error).message);
  } finally {
   loading = false;
  }
 }

 onMount(load);

 const day = (iso: string) => new Date(iso).toLocaleDateString('en-IN', { day: 'numeric', month: 'short', year: 'numeric' });

 async function copy(text: string, what: string) {
  try {
   await navigator.clipboard.writeText(text);
   toast.success(`${what} copied`);
  } catch {
   toast.error('Copying is blocked in this browser');
  }
 }

 function onFileSelected(e: Event) {
  const target = e.currentTarget as HTMLInputElement;
  const file = target.files?.[0];
  if (!file) return;
  uploadFile = file;
  const match = file.name.match(/(\d+\.\d+\.\d+)/);
  if (match) uploadVersion = match[0];
 }

 async function handleUpload(e: SubmitEvent) {
  e.preventDefault();
  if (!uploadFile) {
   toast.error('Choose an installer file (.msi or .exe)');
   return;
  }
  uploading = true;
  uploadProgress = 0;
  try {
   const res = await uploadDownload(uploadFile, uploadVersion, p => uploadProgress = p);
   toast.success(`AnnexOne Desktop ${res.version} uploaded successfully`);
   showForm = false;
   uploadFile = null;
   uploadVersion = '';
   await load();
  } catch (err) {
   if (!locked?.(err)) toast.error((err as Error).message);
  } finally {
   uploading = false;
   uploadProgress = 0;
  }
 }

 async function remove(file: string) {
  if (!confirm(`Are you sure you want to delete ${file}? This cannot be undone.`)) return;
  try {
   await deleteDownload(file);
   toast.success(`Removed ${file}`);
   await load();
  } catch (err) {
   if (!locked?.(err)) toast.error((err as Error).message);
  }
 }
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <div>
   <h3 class="text-lg font-semibold">AnnexOne Desktop Applications</h3>
   <p class="label">Upload and manage Windows installer releases (.msi and .exe). Installers are published to /downloads for users to download.</p>
  </div>
  <Button size="sm" onclick={() => showForm = !showForm}>
   {#if showForm}Cancel{:else}<Upload data-icon="inline-start"/>Upload application{/if}
  </Button>
 </div>

 {#if showForm}
  <form class="grid max-w-xl gap-4 rounded-xl border bg-muted/30 p-5" onsubmit={handleUpload}>
   <div class="flex items-center gap-2">
    <Upload class="size-5"/>
    <h4 class="font-semibold">Upload Printing Installer with Version</h4>
   </div>
   <p class="label">Choose a Windows installer (.msi or .exe). It will be saved with the version specified and hosted immediately on the downloads page.</p>
   <label class="field">
    <span class="label">Installer file (.msi or .exe)</span>
    <input type="file" accept=".msi,.exe" required onchange={onFileSelected} class="block w-full text-sm file:mr-3 file:rounded-md file:border-0 file:bg-primary file:px-3 file:py-1.5 file:text-sm file:font-medium file:text-primary-foreground hover:file:opacity-90"/>
   </label>
   <label class="field">
    <span class="label">Version (e.g. 1.4.0)</span>
    <Input type="text" placeholder="1.4.0" bind:value={uploadVersion} required pattern="\d+\.\d+\.\d+"/>
   </label>
   <div class="flex justify-end gap-2 pt-2">
    <Button type="button" variant="outline" size="sm" onclick={() => showForm = false} disabled={uploading}>Cancel</Button>
    <Button type="submit" size="sm" disabled={uploading || !uploadFile}>{uploading ? `Uploading ${uploadProgress > 0 ? `${uploadProgress}%` : '…'}` : 'Upload and publish'}</Button>
   </div>
  </form>
 {/if}

 <div class="overflow-x-auto rounded-2xl border px-2">
  {#if list && list.length > 0}
   <Table.Root class="data-table w-full">
    <thead>
     <tr>
      <th>Version</th>
      <th>File</th>
      <th class="num">Size</th>
      <th>SHA-256</th>
      <th>Published</th>
      <th class="text-right">Actions</th>
     </tr>
    </thead>
    <tbody>
     {#each list as d, i (d.file)}
      <tr>
       <td class="font-medium whitespace-nowrap">
        {d.app} {d.version}
        {#if i === 0}
         <Badge class="ml-2 bg-emerald-600 text-white">Latest</Badge>
        {/if}
       </td>
       <td class="text-xs break-all">{d.file}</td>
       <td class="num tabular-nums">{megabytes(d.size)}</td>
       <td>
        <div class="flex items-center gap-1.5">
         <code class="text-xs font-mono">{d.sha256.slice(0, 16)}…</code>
         <button type="button" class="rounded p-0.5 hover:bg-muted" title="Copy full SHA-256" onclick={() => copy(d.sha256, 'SHA-256')}>
          <Copy class="size-3.5"/>
         </button>
        </div>
       </td>
       <td class="whitespace-nowrap">{day(d.updatedAt)}</td>
       <td>
        <div class="flex items-center justify-end gap-2">
         <a href={d.url} download={d.file} class="inline-flex items-center gap-1 text-xs font-medium underline underline-offset-4 hover:text-black">
          <Download class="size-3.5"/>Download
         </a>
         <button type="button" class="rounded p-1 text-muted-foreground hover:bg-muted hover:text-destructive" title="Delete installer" aria-label={`Delete ${d.file}`} onclick={() => remove(d.file)}>
          <Trash2 class="size-3.5"/>
         </button>
        </div>
       </td>
      </tr>
     {/each}
    </tbody>
   </Table.Root>
  {:else}
   <div class="py-10 text-center">
    <p class="label">{loading ? 'Loading installers…' : 'No AnnexOne Desktop installer has been uploaded yet.'}</p>
    {#if !loading}
     <Button variant="outline" size="sm" class="mt-3" onclick={() => showForm = true}>
      <Upload data-icon="inline-start"/>Upload first version
     </Button>
    {/if}
   </div>
  {/if}
 </div>
</div>
