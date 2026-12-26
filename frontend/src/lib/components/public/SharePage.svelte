<script lang="ts">
 import { onMount } from 'svelte';
 import { Download, File as FileIcon, Folder, HardDrive } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { api, type Reply } from '$lib/api';
 import { bytes as fmtBytes, whenLabel } from '$lib/types';

 interface SharedItem { id: string; type: 'folder'|'file'; name: string; mime?: string; size: number; shareOnce?: boolean }
 interface SharedView { item: SharedItem; children?: SharedItem[]; owner?: string; until?: string }

 let { token }: { token: string } = $props();
 let data = $state<SharedView | null>(null);
 let error = $state('');
 let loading = $state(true);
 // A link for one download: its first download ends it, so the file is not shown here, and the button goes once it is used.
 let used = $state(false);
 // A link for a time says when it ends, and the page closes itself then, as the server does.
 let over = $state(false);
 $effect(() => { const left = data?.until ? new Date(data.until).getTime() - Date.now() : Infinity; if (left > 2 ** 31 - 1) return; const t = setTimeout(() => over = true, Math.max(0, left)); return () => clearTimeout(t); });

 const fileUrl = (itemId?: string, inline = false) => `/api/public/storage/${encodeURIComponent(token)}/file?${new URLSearchParams({ ...(itemId ? { item: itemId } : {}), ...(inline ? { inline: '1' } : {}) }).toString()}`;

 onMount(() => {
  api<Reply<SharedView>>(`/public/storage/${encodeURIComponent(token)}`)
   .then(r => data = r.data)
   .catch(e => error = (e as Error).message)
   .finally(() => loading = false);
 });
</script>

<div class="mx-auto grid min-h-dvh max-w-3xl content-start gap-4 p-4 sm:p-8">
 {#if loading}
  <p class="label py-16 text-center">Loading shared item…</p>
 {:else if error || !data || over}
  <div class="grid justify-items-center gap-2 rounded-lg border p-8 text-center">
   <HardDrive class="text-muted-foreground size-8"/>
   <p class="font-medium">{error || (over ? 'This link has ended' : 'This shared item is not available')}</p>
   {#if over}<p class="label">Ask {data?.owner ?? 'the business'} for a new one.</p>{/if}
  </div>
 {:else}
  {const item = $derived(data.item)}
  <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border p-4">
   <div class="flex min-w-0 items-center gap-3">
    <span class="grid size-10 shrink-0 place-items-center rounded-lg bg-muted">
     {#if item.type === 'folder'}<Folder class="size-5"/>{:else}<FileIcon class="size-5"/>{/if}
    </span>
    <div class="min-w-0">
     <h1 class="text-lg font-semibold break-words" translate="no">{item.name}</h1>
     <p class="label">{data.owner ? `Shared by ${data.owner}` : 'Shared file'}{item.type === 'file' ? ` · ${fmtBytes(item.size)}` : ''}</p>
    </div>
   </div>
   {#if item.type === 'file'}
    {#if used}<p class="label">Download started. This link has been used.</p>{:else}<Button href={fileUrl()} download={item.name} onclick={() => { if (item.shareOnce) setTimeout(() => used = true); }}><Download data-icon="inline-start"/>Download</Button>{/if}
   {/if}
  </div>
  {#if data.until}<p class="label">This link works until {whenLabel(data.until)}.</p>{/if}
  {#if item.shareOnce && !used}<p class="label">This link is for one download: it stops working once {item.type === 'file' ? 'the file' : 'one file'} is downloaded.</p>{/if}

  {#if item.type === 'file'}
   {#if item.shareOnce}
    <p class="label py-8 text-center">No preview: opening it here would use the link.</p>
   {:else if item.mime?.startsWith('image/')}
    <img src={fileUrl(undefined, true)} alt={item.name} class="max-h-[75vh] w-full rounded-lg border object-contain bg-muted/30"/>
   {:else if item.mime?.startsWith('video/')}
    <video src={fileUrl(undefined, true)} controls playsinline preload="metadata" class="max-h-[75vh] w-full rounded-lg bg-black"><track kind="captions"/></video>
   {:else if item.mime?.startsWith('audio/')}
    <audio src={fileUrl(undefined, true)} controls class="w-full"></audio>
   {/if}
  {:else}
   <div class="grid gap-2">
    {#each data.children ?? [] as child (child.id)}
     <div class="flex items-center justify-between gap-3 rounded-lg border p-3">
      <div class="flex min-w-0 items-center gap-2.5">
       {#if child.type === 'folder'}<Folder class="size-4 shrink-0"/>{:else}<FileIcon class="size-4 shrink-0"/>{/if}
       <span class="truncate font-medium" translate="no">{child.name}</span>
       {#if child.type === 'file'}<span class="label shrink-0">{fmtBytes(child.size)}</span>{/if}
      </div>
      {#if child.type === 'file'}
       <Button variant="outline" size="sm" disabled={used} href={fileUrl(child.id)} download={child.name} onclick={() => { if (item.shareOnce) setTimeout(() => used = true); }}><Download data-icon="inline-start"/>Download</Button>
      {/if}
     </div>
    {:else}
     <p class="label py-8 text-center">This folder is empty.</p>
    {/each}
   </div>
  {/if}
 {/if}
</div>
