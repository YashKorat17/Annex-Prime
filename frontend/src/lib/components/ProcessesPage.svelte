<script lang="ts">
 import { Tabs } from 'bits-ui';
 import ProcessJobs from './ProcessJobs.svelte';
 import ProcessTypes from './ProcessTypes.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { processRows } from '$lib/types';
 // /processes: the processes of this metal's products as Annex Enterprise's jobs (a product made for a customer through steps), and the
 // process catalogue they come from. A customer's and an employee's page list their own jobs; product pages show no processes.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let tab = $state('jobs');
 let rows = $derived(processRows(store.view));
</script>
<div class="grid gap-4">
 <div><h2 class="text-xl font-semibold">Processes</h2><p class="label">Products being made for customers, step by step. Link a work to a step on the work's form and saving it finishes the step.</p></div>
 <Tabs.Root bind:value={tab} class="grid gap-4">
  <Tabs.List class="no-print flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Processes">
   {#each [['jobs', 'Jobs'], ['types', 'Process types']] as [value, label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
  </Tabs.List>
  <Tabs.Content value="jobs"><ProcessJobs {store} {rows} {writable}/></Tabs.Content>
  <Tabs.Content value="types"><ProcessTypes {store} {writable}/></Tabs.Content>
 </Tabs.Root>
</div>
