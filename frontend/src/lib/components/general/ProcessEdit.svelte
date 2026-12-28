<script lang="ts">
 import { Check } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import Combobox from './Combobox.svelte';
 import EmployeePicks from './EmployeePicks.svelte';
 import RateFields from './RateFields.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { untrack } from 'svelte';
 import { inMetal, money, partyOption, selfCustomer, selfLabel, rateBasis, flatRate, stepEmployees, workTypes, type ERPRecord, type Process } from '$lib/types';

 let { store, product, step = $bindable(null) }: { store: WorkspaceStore; product: ERPRecord; step?: Process | null } = $props();
 let name = $state('');
 let customerId = $state('');
 let templateId = $state('');
 let employeeIds = $state<string[]>([]);
 let busy = $state(false);
 let error = $state('');
 let price = $state<number | undefined>();
 let piece = $state<number | undefined>();

 const rupees = (paise?: number) => (paise ? paise / 100 : undefined);
 const paise = (v?: number) => Math.round((v || 0) * 100);

 $effect(() => {
  if (step) {
   name = step.name;
   customerId = step.customerId ?? '';
   templateId = step.templateId ?? '';
   employeeIds = [...stepEmployees(step)];
   price = rupees(step.ratePaise);
   piece = rupees(step.pieceRatePaise);
   error = '';
   // What its pickers go through: a customer's or an employee's page does not hold these lists.
   untrack(() => void store.need(['customers', 'employees']).catch(e => { error = (e as Error).message; }));
  }
 });

 const self = { value: selfCustomer, label: selfLabel, hint: "The company's own work, for its own stock", text: 'self company own work stock', exact: [] };
 let customers = $derived([self, ...store.records.filter(r => r.kind === 'customers' && (inMetal(r, product.metal) || r.id === step?.customerId)).map(partyOption)]);
 let employees = $derived(store.records.filter(r => r.kind === 'employees' && (inMetal(r, product.metal) || employeeIds.includes(r.id))));
 let basis = $derived(rateBasis(store.company, { templateId }));

 async function save(e: SubmitEvent) {
  e.preventDefault();
  if (!step) return;
  if (!name.trim()) { error = 'Please enter a step name.'; return; }
  const rates = { ratePaise: paise(price), pieceRatePaise: paise(piece) };
  if (Object.values(rates).some(v => v < 0)) { error = 'A rate cannot be below zero.'; return; }
  busy = true; error = '';
  try {
   toast.success((await store.changeProcess(product, step.id, { name: name.trim(), customerId, templateId, employeeIds, ...rates })).message);
   step = null;
  } catch (err) {
   error = (err as Error).message;
  } finally {
   busy = false;
  }
 }
</script>

<Dialog.Root open={!!step} onOpenChange={o => { if (!o) step = null; }}>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
  <Dialog.Header>
   <Dialog.Title>Edit {step?.name}</Dialog.Title>
   <Dialog.Description>{step?.code} on {product.name}. Customer rate and work template.</Dialog.Description>
  </Dialog.Header>
  <form class="grid gap-4" onsubmit={save}>
   <label class="field">
    <span class="label">Step Name</span>
    <Input bind:value={name} placeholder="e.g. Wax, Diamond, Melting..." required/>
   </label>
   <div class="field">
    <span class="label">Customer (optional; Self is the company's own work)</span>
    <Combobox label="Customer" placeholder="Search a customer, pick Self, or leave blank for stock" options={customers} bind:value={customerId}/>
    {#if customerId}
     <button type="button" class="label justify-self-start hover:text-black hover:underline" onclick={() => customerId = ''}>Not for a customer</button>
    {/if}
   </div>
   <label class="field">
    <span class="label">Work template (its type sets what customer rates are per)</span>
    <NativeSelect class="w-full" bind:value={templateId}>
     <option value="">None: a price for the whole step</option>
     {#each store.company.workTemplates ?? [] as t (t.id)}
      <option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>
     {/each}
    </NativeSelect>
   </label>
   <div class="field">
    <span class="label">Employees (assigned group)</span>
    <EmployeePicks {employees} bind:value={employeeIds} label={`${name || 'this step'}'s group`}/>
   </div>
   <div class="grid gap-3">
    <RateFields {basis} bind:gram={price} bind:piece who={customerId === selfCustomer ? 'Worth' : 'Customer'}/>
   </div>
   <p class="rounded-md bg-muted px-3 py-2 text-xs text-muted-foreground">
    {#if customerId === selfCustomer}
     The company's own work: nobody pays for it.
    {:else}
     Customer rate is billed when works linked to this step are completed. Employee rates are added from the Work page when work entries are created.
    {/if}
   </p>
   {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
   <Dialog.Footer>
    <Button type="button" variant="ghost" onclick={() => step = null}>Cancel</Button>
    <Button type="submit" disabled={busy}><Check data-icon="inline-start"/>{busy ? 'Saving…' : 'Save'}</Button>
   </Dialog.Footer>
  </form>
 </Dialog.Content>
</Dialog.Root>
