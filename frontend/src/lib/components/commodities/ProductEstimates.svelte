<script lang="ts">
 import { untrack } from 'svelte';
 import { Calculator } from '@lucide/svelte';
 import { api, type Reply } from '$lib/api';
 import { percent } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { MeltEstimate } from './PurityEstimate.svelte';
 // The newest purity estimates linked to a product, on its page (Stocks & details); nothing shows while there are none. Each opens in
 // the Purity estimator.
 let { store, productId }: { store: WorkspaceStore; productId: string } = $props();
 let list = $state.raw<MeltEstimate[]>([]);
 $effect(() => { void store.changes.melting; const id = productId; untrack(() => void api<Reply<MeltEstimate[]>>(`/melting/estimates?product=${encodeURIComponent(id)}`).then(r => { if (id === productId) list = r.data ?? []; }).catch(() => { /* the page is whole without them */ })); });
</script>

{#if list.length}<div class="no-print grid gap-1.5"><div class="label">Purity estimates</div><div class="flex flex-wrap gap-2">{#each list as e (e.id)}<a href={`/melting?estimate=${encodeURIComponent(e.id)}`} class="hover:bg-muted flex max-w-full min-w-0 items-center gap-2 rounded-md border p-1.5 pr-3">
 <span class="bg-muted text-muted-foreground grid size-9 shrink-0 place-items-center rounded"><Calculator class="size-4"/></span>
 <span class="min-w-0"><span class="block truncate text-sm font-medium" translate="no">{e.name}</span><span class="label block text-xs tabular-nums">{percent(e.touchBps)}</span></span></a>{/each}</div></div>{/if}
