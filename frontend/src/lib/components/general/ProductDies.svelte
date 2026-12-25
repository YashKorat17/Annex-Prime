<script lang="ts">
 import { untrack } from 'svelte';
 import { Stamp } from '@lucide/svelte';
 import { api, type Reply } from '$lib/api';
 import type { Die } from '$lib/dies';
 import { imageSrc } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The dies that make a product, on its page (Stocks & details); nothing shows while there are none. Each opens on the Dies page.
 let {store,productId}:{store:WorkspaceStore;productId:string}=$props();
 let dies=$state.raw<Die[]>([]);
 $effect(()=>{void store.changes.dies;const id=productId;untrack(()=>void api<Reply<Die[]>>(`/dies?product=${encodeURIComponent(id)}`).then(r=>{dies=r.data??[]}).catch(()=>{/* the page is whole without them */}))});
</script>

{#if dies.length}<div class="no-print grid gap-1.5"><div class="label">Dies</div><div class="flex flex-wrap gap-2">{#each dies as d (d.id)}<a href={`/dies?die=${encodeURIComponent(d.code)}`} class="hover:bg-muted flex max-w-full min-w-0 items-center gap-2 rounded-md border p-1.5 pr-3">
 {#if d.images?.length}<img src={imageSrc(d.images[0],true)} alt="" loading="lazy" decoding="async" class="size-9 shrink-0 rounded object-cover"/>{:else}<span class="bg-muted text-muted-foreground grid size-9 shrink-0 place-items-center rounded"><Stamp class="size-4"/></span>{/if}
 <span class="min-w-0" translate="no"><span class="block truncate text-sm font-medium">{d.name}</span><span class="label block truncate font-mono text-xs">{d.code}</span></span></a>{/each}</div></div>{/if}
