<script lang="ts">
 import { Save } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import Combobox from './Combobox.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { inMetal, money, partyOption, selfCustomer, selfLabel, processProfit, workTypes, type ERPRecord, type Process } from '$lib/types';
 // Changes a step: who it is made for (a customer, or Self: the company's own work) and the customer's rate, the employee it is given to and
 // the employee's rate (the difference is the company's profit), and its work template. step: the one open, null shut.
 let { store, product, step = $bindable(null) }: { store: WorkspaceStore; product: ERPRecord; step?: Process | null } = $props();
 let customerId = $state(''); let price = $state<number | undefined>(); let employeeId = $state(''); let cost = $state<number | undefined>(); let templateId = $state(''); let busy = $state(false); let error = $state('');
 $effect(() => { if (step) { customerId = step.customerId ?? ''; price = step.ratePaise ? step.ratePaise / 100 : undefined; employeeId = step.employeeId ?? ''; cost = step.employeeRatePaise ? step.employeeRatePaise / 100 : undefined; templateId = step.templateId ?? ''; error = ''; } });
 const self = { value: selfCustomer, label: selfLabel, hint: "The company's own work, for its own stock", text: 'self company own work stock', exact: [] };
 let customers = $derived([self, ...store.records.filter(r => r.kind === 'customers' && (inMetal(r, product.metal) || r.id === step?.customerId)).map(partyOption)]);
 let employees = $derived(store.records.filter(r => r.kind === 'employees' && (inMetal(r, product.metal) || r.id === step?.employeeId)).map(partyOption));
 let profit = $derived(processProfit({ customerId, ratePaise: Math.round((price || 0) * 100), employeeRatePaise: Math.round((cost || 0) * 100) }));
 async function save(e: SubmitEvent) {
  e.preventDefault(); if (!step) return;
  const ratePaise = Math.round((price || 0) * 100), employeeRatePaise = Math.round((cost || 0) * 100);
  if (ratePaise < 0 || employeeRatePaise < 0) { error = 'A rate cannot be below zero.'; return; }
  busy = true; error = '';
  try { toast.success((await store.changeProcess(product, step.id, { customerId, ratePaise, employeeId, employeeRatePaise, templateId })).message); step = null; }
  catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
</script>
<Dialog.Root open={!!step} onOpenChange={o => { if (!o) step = null; }}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Edit {step?.name}</Dialog.Title><Dialog.Description>{step?.code} on {product.name}. Who it is made for and their rate, the employee who does it and their rate, and the work template.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={save}>
  <div class="field"><span class="label">Customer (optional; Self is the company's own work)</span><Combobox label="Customer" placeholder="Search a customer, pick Self, or leave blank for stock" options={customers} bind:value={customerId}/>
   {#if customerId}<button type="button" class="label justify-self-start hover:text-black hover:underline" onclick={() => customerId = ''}>Not for a customer</button>{/if}</div>
  <div class="field"><span class="label">Employee (optional)</span><Combobox label="Employee" placeholder="Search an employee" options={employees} bind:value={employeeId}/>
   {#if employeeId}<button type="button" class="label justify-self-start hover:text-black hover:underline" onclick={() => employeeId = ''}>Not given to anyone yet</button>{/if}</div>
  <div class="grid grid-cols-2 gap-3">
   <label class="field"><span class="label">{customerId === selfCustomer ? 'Worth (₹, no customer pays)' : 'Customer rate (₹)'}</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={price} placeholder="0"/></label>
   <label class="field"><span class="label">Employee rate (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={cost} placeholder="0"/></label>
  </div>
  <p class={['rounded-md bg-muted px-3 py-2 text-sm tabular-nums', profit < 0 && 'text-red-700']}>{customerId === selfCustomer ? `The company's own work: it pays the employee ${money(Math.round((cost || 0) * 100))}.` : `Company profit: ${money(profit)} (customer rate less employee rate)`}</p>
  <label class="field"><span class="label">Work template</span><select class="select" bind:value={templateId}><option value="">None</option>{#each store.company.workTemplates ?? [] as t (t.id)}<option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>{/each}</select></label>
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer><Button type="button" variant="ghost" onclick={() => step = null}>Cancel</Button><Button type="submit" disabled={busy}><Save data-icon="inline-start"/>{busy ? 'Saving…' : 'Save'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
