<script lang="ts">
 import { Copy, Link as LinkIcon, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import SettingToggle from './SettingToggle.svelte';
 import { api, type Reply } from '$lib/api';
 import { ended, shareUrl, spans, type StorageItem } from '$lib/storage';
 import { whenLabel } from '$lib/types';
 // The links that open one file or folder to anyone who has them: each for a time, for one download, or both, and any number of them side
 // by side, so one person's link ends without ending another's. The server refuses a link from its end on.
 let {item,onclose,onsaved}:{item:StorageItem;onclose:()=>void;onsaved:()=>void}=$props();
 // svelte-ignore state_referenced_locally
 let it=$state(item);
 let minutes=$state('5');let once=$state(false);let busy=$state(false);
 let links=$derived((it.links??[]).filter(l=>!ended(l.until)));
 async function copy(token:string){try{await navigator.clipboard.writeText(shareUrl(token));toast.success('Link copied')}catch{toast.error('Could not copy the link. Select it and copy it yourself.')}}
 async function run(call:()=>Promise<Reply<StorageItem>>){busy=true;try{it=(await call()).data;onsaved();return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 async function make(){const had=new Set((it.links??[]).map(l=>l.token));
  if(await run(()=>api<Reply<StorageItem>>(`/storage/${it.id}/links`,'POST',{minutes:Number(minutes)||undefined,once}))){const made=(it.links??[]).find(l=>!had.has(l.token));if(made)await copy(made.token)}}
 const end=(token:string)=>run(()=>api<Reply<StorageItem>>(`/storage/${it.id}/links`,'POST',{remove:token}));
 // The one link an item could have before v1.82: it has no end, and stays until it is ended here.
 const endOld=()=>run(()=>api<Reply<StorageItem>>(`/storage/${it.id}/share`,'POST',{enabled:false}));
</script>

{#snippet row(token:string,says:string,stop:()=>void)}<li class="grid gap-1 rounded-md border p-2.5"><div class="flex items-center gap-2"><code class="min-w-0 flex-1 truncate text-xs select-all" translate="no">{shareUrl(token)}</code><Button size="sm" variant="outline" onclick={()=>copy(token)}><Copy data-icon="inline-start"/>Copy</Button><Button size="icon-sm" variant="ghost" disabled={busy} title="End this link now" aria-label="End this link now" onclick={stop}><X/></Button></div><p class="label">{says}</p></li>{/snippet}

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title class="break-words">Links to <span translate="no">{it.name}</span></Dialog.Title><Dialog.Description>Anyone with a link can open {it.type==='folder'?'this folder and download the files in it':'and download this file'}, without signing in, until the link ends.</Dialog.Description></Dialog.Header>
 <div class="grid gap-4">
  <div class="grid gap-3 rounded-md border p-3">
   <label class="grid gap-1.5"><span class="label">The link works for</span><NativeSelect class="w-full" bind:value={minutes}>{#each spans as [n,t] (n)}<option value={String(n)}>{n?t:'No end, until you end it'}</option>{/each}</NativeSelect></label>
   {#if it.type==='file'}<SettingToggle bind:checked={once} hint="The link ends once the file is downloaded.">One download only</SettingToggle>{/if}
   <Button disabled={busy} onclick={make}><LinkIcon data-icon="inline-start"/>Make a link and copy it</Button>
  </div>
  <div class="grid gap-2"><span class="label">Links that work now</span>
   {#if links.length||it.shareToken}<ul class="grid gap-2">
    {#each links as l (l.token)}{@render row(l.token,[l.until?`Ends ${whenLabel(l.until)}`:'No end',l.once?'one download':'',`made by ${l.by}`].filter(Boolean).join(' · '),()=>void end(l.token))}{/each}
    {#if it.shareToken}{@render row(it.shareToken,it.shareOnce?'No end · one download':'No end',()=>void endOld())}{/if}</ul>
   {:else}<p class="label rounded-md border border-dashed px-3 py-4 text-center">None.</p>{/if}
  </div>
 </div></Dialog.Content></Dialog.Root>
