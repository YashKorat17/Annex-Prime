<script lang="ts">
 import { untrack } from 'svelte';
 import { Tabs } from 'bits-ui';
 import { Plus, GitBranch, Workflow } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Card from '$lib/components/ui/card';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import Combobox from './Combobox.svelte';
 import ProcessTree from './ProcessTree.svelte';
 import ProcessSteps from './ProcessSteps.svelte';
 import ProcessTypeQuickAdd from './ProcessTypeQuickAdd.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, inMetal, partyOption, processProgress, processTemplate, selfCustomer, selfLabel, type ERPRecord, type Process } from '$lib/types';
 // A product's processes, as in Annex Enterprise's product page: add steps from the process catalogue, each optionally for a customer at
 // their price, see them as a tree, and move each between pending, in process and done. A work linked to a step (on the work's form)
 // finishes it, or puts it in process when the step is split among workers. The Processes page lists them as customers' jobs.
 let { product, store, writable }: { product: ERPRecord; store: WorkspaceStore; writable: boolean } = $props();
 let processes = $derived(product.processes ?? []);
 let progress = $derived(processProgress(product));
 let unfinished = $derived(processes.filter(p => p.status !== 'done'));
 let finished = $derived(processes.filter(p => p.status === 'done'));
 let tab = $state('unfinished');
 // The next step's customer starts as the last step's, as a job's steps are mostly for one customer.
 // So does the employee: the next step goes to whoever had the last one, until changed.
 let picked = $state(''); let customerId = $state(untrack(() => product.processes?.at(-1)?.customerId ?? '')); let price = $state<number | undefined>(); let busy = $state(false);
 let employeeId = $state(untrack(() => product.processes?.at(-1)?.employeeId ?? '')); let cost = $state<number | undefined>();
 const self = { value: selfCustomer, label: selfLabel, hint: "The company's own work, for its own stock", text: 'self company own work stock', exact: [] };
 let customers = $derived([self, ...store.records.filter(r => r.kind === 'customers' && (inMetal(r, product.metal) || r.id === customerId)).map(partyOption)]);
 let employees = $derived(store.records.filter(r => r.kind === 'employees' && (inMetal(r, product.metal) || r.id === employeeId)).map(partyOption));
 // Picking a type puts its usual rates in, to change before adding.
 $effect(() => { const t = (store.company.processTypes ?? []).find(x => x.name === picked); price = t?.ratePaise ? t.ratePaise / 100 : undefined; cost = t?.employeeRatePaise ? t.employeeRatePaise / 100 : undefined; });
 let profit = $derived((customerId === selfCustomer ? 0 : Math.round((price || 0) * 100)) - Math.round((cost || 0) * 100));
 const employee = (id: string) => store.records.find(r => r.kind === 'employees' && r.id === id)?.name ?? '';
 const customerName = (id?: string) => id === selfCustomer ? selfLabel : id ? store.records.find(r => r.kind === 'customers' && r.id === id)?.name ?? '' : '';
 const detail = (p: Process) => [processTemplate(store.company, p)?.name, customerName(p.customerId) && `for ${customerName(p.customerId)}`, p.ratePaise ? money(p.ratePaise) : ''].filter(Boolean).join(' · ');
 async function add() {
  const t = (store.company.processTypes ?? []).find(x => x.name === picked);
  if (!t) { toast.error('Pick a process type to add.'); return; }
  busy = true;
  try { toast.success((await store.addProcesses(product, [{ name: t.name, customerId, ratePaise: Math.round((price || 0) * 100), employeeId, employeeRatePaise: Math.round((cost || 0) * 100) }])).message); picked = ''; }
  catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
</script>
<section class="grid gap-4">
 <h3 class="flex flex-wrap items-center gap-2 font-medium"><Workflow class="size-4"/>Processes<span class="label font-normal">· {progress.total} process{progress.total === 1 ? '' : 'es'} · {progress.done} done · {progress.running} running</span><a class="label ml-auto font-normal hover:text-black hover:underline" href="/processes">All processes</a></h3>
 {#if writable}<Card.Root class="no-print">
  <Card.Header><Card.Title>Add process</Card.Title><Card.Description>Pick from your reusable process catalogue, or add a new type here. Name the customer it is made for (or Self, the company's own work) and the employee who does it, each at their rate: the difference is the company's profit.</Card.Description></Card.Header>
  <Card.Content><div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-[1fr_1fr_1fr_7rem_7rem_auto] lg:items-end">
   <div class="field"><span class="label">Process type</span><ProcessTypeQuickAdd {store} {writable} bind:value={picked}/></div>
   <div class="field"><span class="label">Customer (optional)</span><Combobox label="Customer" placeholder="For stock, or pick Self" options={customers} bind:value={customerId}/></div>
   <div class="field"><span class="label">Employee (optional)</span><Combobox label="Employee" placeholder="Not given yet" options={employees} bind:value={employeeId}/></div>
   <label class="field"><span class="label">{customerId === selfCustomer ? 'Worth (₹)' : 'Customer rate (₹)'}</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={price} placeholder="0"/></label>
   <label class="field"><span class="label">Employee rate (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={cost} placeholder="0"/></label>
   <Button disabled={busy || !picked} onclick={add}><Plus data-icon="inline-start"/>Add process</Button>
  </div>
  {#if price || cost}<p class={['label mt-2 tabular-nums', profit < 0 && 'text-red-700']}>{customerId === selfCustomer ? `The company's own work: it pays the employee ${money(Math.round((cost || 0) * 100))}.` : `Company profit on this step: ${money(profit)}`}</p>{/if}</Card.Content>
 </Card.Root>{/if}
 <Card.Root>
  <Card.Header><Card.Title class="flex items-center gap-2"><GitBranch class="size-4"/>Process tree</Card.Title><Card.Description>The full making flow of this product, in order, with each step's status and who worked on it.</Card.Description></Card.Header>
  <Card.Content><ProcessTree {processes} {employee} {detail} emptyText="No processes yet. Add one from the catalogue above."/></Card.Content>
 </Card.Root>
 <Card.Root>
  <Card.Header><Card.Title>Processes</Card.Title><Card.Description>Set a status from its list, right-click a row, or use the shortcut buttons. A process also finishes when a work linked to it is saved on the Works page.</Card.Description></Card.Header>
  <Card.Content><Tabs.Root bind:value={tab} class="grid gap-3">
   <Tabs.List class="no-print flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Processes">
    {#each [['unfinished', `Unfinished (${unfinished.length})`], ['finished', `Finished (${finished.length})`]] as [value, label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
   </Tabs.List>
   <Tabs.Content value="unfinished"><ProcessSteps {store} {product} steps={unfinished} {writable} empty={processes.length ? 'No unfinished processes: all steps are done.' : 'No processes yet. Add one from the catalogue above.'}/></Tabs.Content>
   <Tabs.Content value="finished"><ProcessSteps {store} {product} steps={finished} {writable} empty="No finished processes yet."/></Tabs.Content>
  </Tabs.Root></Card.Content>
 </Card.Root>
</section>
