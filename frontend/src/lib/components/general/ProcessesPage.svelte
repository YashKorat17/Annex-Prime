<script lang="ts">
 import ProcessJobs from './ProcessJobs.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { processRows } from '$lib/types';
 // /processes: products being made for customers or stock through making steps (e.g. Wax, Diamond, Melting, Filing, Gold).
 // A customer's and an employee's page list their own jobs; product pages show steps.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let rows = $derived(processRows(store.view));
</script>
<div class="grid gap-4">
 <div>
  <h2 class="text-2xl font-semibold tracking-tight">Processes</h2>
  <p class="label">Products being made for customers or stock step by step. Each step is linked to a work template with customer rates. Linked works bill the customer and pay the employee; the difference is your profit.</p>
 </div>
 <ProcessJobs {store} {rows} {writable}/>
</div>
