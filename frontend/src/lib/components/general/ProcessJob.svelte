<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { Plus, Check, Trash2, ArrowUp, ArrowDown, Sparkles, Layers, Workflow } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import Combobox from './Combobox.svelte';
 import EmployeePicks from './EmployeePicks.svelte';
 import RateFields from './RateFields.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, partyOption, inMetal, workTypes, selfCustomer, selfLabel, rateBasis, flatRate, stepEmployees, worksByStep, type ProcessStep, type ProcessJob, type WorkTemplate } from '$lib/types';

 let { store, open = $bindable(false), customer = '', product = '', job, writable, onsaved }:
  { store: WorkspaceStore; open?: boolean; customer?: string; product?: string; job?: ProcessJob; writable: boolean; onsaved?: (customerId: string) => void } = $props();

 type Row = {
  id?: string;
  name: string;
  templateId: string;
  price?: number;
  piece?: number;
  employeeIds: string[];
  status?: string;
  works: number;
 };

 let processName = $state('');
 let customerId = $state('');
 let productId = $state('');
 let employeeId = $state('');
 let rows = $state<Row[]>([]);
 let busy = $state(false);
 let error = $state('');

 const rupees = (paise?: number) => (paise ? paise / 100 : undefined);
 const paise = (v?: number) => Math.round((v || 0) * 100);

 $effect(() => {
  if (open) untrack(() => {
   const by = job ? worksByStep(store.near) : new Map();
   // What its pickers go through: a customer's or an employee's page does not hold these lists.
   void store.need(['products', 'customers', 'employees']).catch(e => { error = (e as Error).message; });
   customerId = job ? job.customerId : customer;
   productId = job?.product.id ?? product;
   processName = job?.name ?? (job?.product.name ? `${job.product.name} Process` : '');
   employeeId = '';
   error = '';
   rows = job
    ? job.steps.map(s => ({
       id: s.id,
       name: s.name,
       templateId: s.templateId ?? '',
       price: rupees(s.ratePaise),
       piece: rupees(s.pieceRatePaise),
       employeeIds: [...stepEmployees(s)],
       status: s.status,
       works: by.get(s.id)?.length ?? 0
      }))
    : [];
  });
 });

 let products = $derived(store.view.filter(r => r.kind === 'products'));
 let chosen = $derived(job?.product ?? products.find(p => p.id === productId));
 let metal = $derived(chosen?.metal ?? store.metal);
 const self = { value: selfCustomer, label: selfLabel, hint: "The company's own work, for its own stock", text: 'self company own work stock', exact: [] };
 let customers = $derived([self, ...store.records.filter(r => r.kind === 'customers' && (inMetal(r, metal) || r.id === customerId)).map(partyOption)]);
 let employees = $derived(store.records.filter(r => r.kind === 'employees' && (inMetal(r, metal) || rows.some(x => x.employeeIds.includes(r.id)))));
 let employeeOptions = $derived(employees.map(partyOption));
 let productOptions = $derived(products.map(p => ({
  value: p.id,
  label: p.name,
  hint: `${p.code}${p.category ? ` · ${p.category}` : ''} · ${(p.processes ?? []).length} steps`,
  text: `${p.name} ${p.code} ${p.qrCode} ${p.category}`,
  exact: [p.qrCode, p.code]
 })));
 let isSelf = $derived(customerId === selfCustomer);

 // Available work templates (Wax, Diamond, Melting, Filing, Gold, etc.)
 let templates = $derived(store.company.workTemplates ?? []);
 const basisOf = (r: Row) => rateBasis(store.company, r);

 function addTemplateStep(tpl: WorkTemplate) {
  rows.push({
   name: tpl.name,
   templateId: tpl.id,
   price: undefined,
   piece: undefined,
   employeeIds: employeeId ? [employeeId] : [],
   works: 0
  });
 }

 function addCustomStep() {
  rows.push({
   name: '',
   templateId: '',
   price: undefined,
   piece: undefined,
   employeeIds: employeeId ? [employeeId] : [],
   works: 0
  });
 }

 function moveUp(index: number) {
  if (index > 0) {
   const temp = rows[index];
   rows[index] = rows[index - 1];
   rows[index - 1] = temp;
  }
 }

 function moveDown(index: number) {
  if (index < rows.length - 1) {
   const temp = rows[index];
   rows[index] = rows[index + 1];
   rows[index + 1] = temp;
  }
 }

 function giveAll(id: string) {
  if (id) {
   for (const r of rows) {
    if (!r.employeeIds.length) r.employeeIds = [id];
   }
  }
 }

 // If process name is empty and product selected, suggest a process name
 function pickProduct(id: string) {
  productId = id;
  const p = products.find(x => x.id === id);
  if (p && !processName.trim()) {
   processName = `${p.name} Process`;
  }
 }

 async function save(e: SubmitEvent) {
  e.preventDefault();
  if (!chosen) { error = 'Please choose a product to make.'; return; }
  if (!processName.trim()) { error = 'Please enter a process name.'; return; }
  if (!rows.length) { error = job ? 'Keep at least one step, or delete the process from its page.' : 'Add at least one step to this process.'; return; }
  if (rows.some(r => !r.name.trim())) { error = 'Please give each step a name.'; return; }
  if (rows.some(r => [r.price, r.piece].some(v => (v ?? 0) < 0))) { error = 'Rates cannot be negative.'; return; }

  const steps: ProcessStep[] = rows.map(r => ({
   ...(r.id ? { id: r.id } : {}),
   processName: processName.trim(),
   name: r.name.trim(),
   templateId: r.templateId,
   customerId,
   ratePaise: paise(r.price),
   pieceRatePaise: paise(r.piece),
   employeeIds: r.employeeIds
  }));

  busy = true; error = '';
  try {
   const result = await (job
    ? store.saveJob(chosen, job.customerId, steps, processName.trim())
    : store.addProcesses(chosen, steps, processName.trim()));
   toast.success(result.message);
   open = false;
   onsaved?.(customerId);
  } catch (err) {
   error = (err as Error).message;
  } finally {
   busy = false;
  }
 }
</script>

<Dialog.Root bind:open>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-4xl">
  <Dialog.Header>
   <div class="flex items-center gap-2">
    <div class="rounded-lg bg-black/5 p-2 text-foreground"><Workflow class="size-5"/></div>
    <div>
     <Dialog.Title class="text-lg font-semibold">{job ? `Edit Process · ${job.name}` : 'New Process'}</Dialog.Title>
     <Dialog.Description class="text-xs text-muted-foreground">
      Define the sequence of making steps (e.g. Wax, Diamond, Melting, Filing, Gold) with customer rates.
     </Dialog.Description>
    </div>
   </div>
  </Dialog.Header>

  <form class="grid gap-5" onsubmit={save}>
   <!-- Top Form Details -->
   <div class="grid gap-3 rounded-2xl border bg-muted/20 p-4 sm:grid-cols-2 lg:grid-cols-4">
    <label class="field lg:col-span-2">
     <span class="label font-medium text-foreground">Process Name</span>
     <Input
      bind:value={processName}
      placeholder="e.g. Diamond Ring Making, Solitaire 18K..."
      required
      class="bg-white"
     />
    </label>

    <div class="field">
     <span class="label font-medium text-foreground">Product ({metal.toLowerCase()})</span>
     {#if job}
      <p class="flex h-9 items-center rounded-md border bg-white px-3 text-sm font-medium">
       {job.product.name} <span class="label ml-1.5 font-normal">{job.product.code}</span>
      </p>
     {:else}
      <Combobox
       label="Product"
       placeholder="Search product..."
       options={productOptions}
       value={productId}
       onchange={pickProduct}
      />
     {/if}
    </div>

    <div class="field">
     <span class="label font-medium text-foreground">Customer</span>
     <Combobox
      label="Customer"
      placeholder="Select customer or Self"
      options={customers}
      bind:value={customerId}
     />
    </div>
   </div>

   <!-- Steps Section -->
   <div class="grid gap-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
     <div>
      <h3 class="text-sm font-semibold text-foreground">Process Steps</h3>
      <p class="text-xs text-muted-foreground">Click a work template to add a step, or add a custom step.</p>
     </div>
     <div class="flex items-center gap-2">
      <Combobox
       label="Default Employee"
       placeholder="Assign all unassigned to..."
       options={employeeOptions}
       bind:value={employeeId}
       onchange={giveAll}
      />
     </div>
    </div>

    <!-- Quick Add Template Buttons -->
    <div class="flex flex-wrap items-center gap-1.5 rounded-2xl border bg-muted/10 p-2.5">
     <span class="mr-1 text-xs font-medium text-muted-foreground">Add from template:</span>
     {#each templates as tpl (tpl.id)}
      <button
       type="button"
       class="inline-flex items-center gap-1 rounded-full border bg-white px-3 py-1 text-xs font-medium text-foreground shadow-xs hover:border-black/30 hover:bg-muted/50 active:scale-95"
       onclick={() => addTemplateStep(tpl)}
      >
       <Plus class="size-3 text-muted-foreground"/>
       <span>{tpl.name}</span>
       <span class="text-[10px] text-muted-foreground">({workTypes[tpl.type]?.label ?? tpl.type})</span>
      </button>
     {:else}
      {#each ['Wax', 'Diamond Setting', 'Melting', 'Filing & Buff', 'Gold Plating'] as defaultName}
       <button
        type="button"
        class="inline-flex items-center gap-1 rounded-full border bg-white px-3 py-1 text-xs font-medium text-foreground shadow-xs hover:bg-muted/50 active:scale-95"
        onclick={() => rows.push({ name: defaultName, templateId: '', employeeIds: employeeId ? [employeeId] : [], works: 0 })}
       >
        <Plus class="size-3 text-muted-foreground"/>
        <span>{defaultName}</span>
       </button>
      {/each}
     {/each}
     <Button type="button" size="sm" variant="outline" class="h-7 text-xs" onclick={addCustomStep}>
      <Plus class="size-3"/> Custom Step
     </Button>
    </div>

    <!-- Steps Table -->
    {#if rows.length}
     <div class="overflow-x-auto rounded-2xl border bg-white">
      <Table.Root class="data-table w-full text-sm">
       <thead>
        <tr class="bg-muted/40">
         <th class="w-10 text-center">#</th>
         <th class="min-w-40">Step Name</th>
         <th class="min-w-44">Work Template</th>
         <th class="min-w-48">Assignee (Employee)</th>
         <th class="min-w-40 text-right">{isSelf ? 'Step Worth (₹)' : 'Customer Rate (₹)'}</th>
         <th class="w-20 text-center">Reorder</th>
         <th class="w-10"></th>
        </tr>
       </thead>
       <tbody>
        {#each rows as r, i (i)}
         {const b = $derived(basisOf(r))}
         <tr class="hover:bg-muted/20">
          <td class="text-center font-mono text-xs text-muted-foreground">{i + 1}</td>
          <td>
           <Input
            class="h-8 font-medium"
            bind:value={r.name}
            placeholder="Step name (e.g. Wax)"
            required
           />
          </td>
          <td>
           <NativeSelect size="sm" class="w-full" aria-label={`Template of ${r.name}`} bind:value={r.templateId}>
            <option value="">None (fixed price for step)</option>
            {#each templates as t (t.id)}
             <option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>
            {/each}
           </NativeSelect>
          </td>
          <td>
           <EmployeePicks {employees} bind:value={r.employeeIds} label={`${r.name || 'step'}'s worker`} compact/>
          </td>
          <td class="text-right">
           <RateFields
            basis={b}
            bind:gram={r.price}
            bind:piece={r.piece}
            who={isSelf ? 'Worth' : 'Customer'}
            compact
           />
          </td>
          <td>
           <div class="flex items-center justify-center gap-0.5">
            <button
             type="button"
             disabled={i === 0}
             class="rounded p-1 text-muted-foreground hover:bg-muted hover:text-foreground disabled:opacity-30"
             title="Move Up"
             onclick={() => moveUp(i)}
            >
             <ArrowUp class="size-3.5"/>
            </button>
            <button
             type="button"
             disabled={i === rows.length - 1}
             class="rounded p-1 text-muted-foreground hover:bg-muted hover:text-foreground disabled:opacity-30"
             title="Move Down"
             onclick={() => moveDown(i)}
            >
             <ArrowDown class="size-3.5"/>
            </button>
           </div>
          </td>
          <td class="text-center">
           <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            class="text-destructive hover:bg-destructive/10"
            aria-label={`Remove step ${r.name}`}
            onclick={() => rows.splice(i, 1)}
           >
            <Trash2 class="size-4"/>
           </Button>
          </td>
         </tr>
        {/each}
       </tbody>
      </Table.Root>
     </div>

     <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
      <span>{rows.length} step{rows.length === 1 ? '' : 's'} in order ({rows.map(r => r.name || 'Unnamed').join(' → ')})</span>
      <span>Employee rates will be added from the Work page when tasks are assigned and completed.</span>
     </div>
    {:else}
     <div class="flex flex-col items-center justify-center gap-2 rounded-2xl border border-dashed py-8 text-center">
      <Layers class="size-8 text-muted-foreground/40"/>
      <p class="text-sm font-medium text-foreground">No steps added yet</p>
      <p class="text-xs text-muted-foreground">Click any template button above to add steps (e.g. Wax, Diamond, Melting, Filing, Gold).</p>
     </div>
    {/if}
   </div>

   {#if error}
    <p class="rounded-md bg-destructive/10 p-2.5 text-xs font-medium text-destructive" role="alert">{error}</p>
   {/if}

   <Dialog.Footer class="gap-2">
    <Button type="button" variant="ghost" onclick={() => (open = false)}>Cancel</Button>
    <Button type="submit" disabled={busy || !rows.length || !productId}>
     {#if busy}
      Saving...
     {:else}
      <Check data-icon="inline-start"/>
      {job ? 'Save Process' : `Create Process (${rows.length} steps)`}
     {/if}
    </Button>
   </Dialog.Footer>
  </form>
 </Dialog.Content>
</Dialog.Root>
