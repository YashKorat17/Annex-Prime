<script lang="ts">
 import { untrack } from 'svelte';
 import { Plus, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import Combobox from './Combobox.svelte';
 import ProcessTypeQuickAdd from './ProcessTypeQuickAdd.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, partyOption, inMetal, workTypes, type ProcessStep } from '$lib/types';
 // A new job, as in Annex Enterprise: a product made for a customer through steps picked from the process catalogue, each at the customer's
 // price (the process type's usual price to start with) and on a work template. The steps go on the end of the product's chain in one go.
 // customer and product open it on a customer's page or a job; a blank customer makes the steps for stock.
 let { store, open = $bindable(false), customer = '', product = '', writable }: { store: WorkspaceStore; open?: boolean; customer?: string; product?: string; writable: boolean } = $props();
 type Row = { name: string; templateId: string; price?: number };
 let customerId = $state(''); let productId = $state(''); let rows = $state<Row[]>([]); let picked = $state(''); let busy = $state(false); let error = $state('');
 $effect(() => { if (open) { customerId = customer; productId = product; rows = []; picked = ''; error = ''; } });
 let products = $derived(store.view.filter(r => r.kind === 'products'));
 let chosen = $derived(products.find(p => p.id === productId));
 let customers = $derived(store.records.filter(r => r.kind === 'customers' && (inMetal(r, store.metal) || r.id === customerId)).map(partyOption));
 let productOptions = $derived(products.map(p => ({ value: p.id, label: p.name, hint: `${p.code}${p.category ? ` · ${p.category}` : ''} · ${(p.processes ?? []).length} steps`, text: `${p.name} ${p.code} ${p.qrCode} ${p.category}`, exact: [p.qrCode, p.code] })));
 let total = $derived(rows.reduce((s, r) => s + Math.round((r.price || 0) * 100), 0));
 // Picking a process type adds it as a step with its template and usual price; the same type can come more than once.
 $effect(() => { const name = picked; if (!name) return; const t = untrack(() => (store.company.processTypes ?? []).find(x => x.name === name)); untrack(() => rows.push({ name, templateId: t?.templateId ?? '', price: t?.ratePaise ? t.ratePaise / 100 : undefined })); picked = ''; });
 async function save(e: SubmitEvent) {
  e.preventDefault();
  if (!chosen) { error = 'Choose the product to make.'; return; }
  if (!rows.length) { error = 'Add at least one process.'; return; }
  if (rows.some(r => (r.price ?? 0) < 0)) { error = 'A price cannot be below zero.'; return; }
  const steps: ProcessStep[] = rows.map(r => ({ name: r.name, templateId: r.templateId, customerId, ratePaise: Math.round((r.price || 0) * 100) }));
  busy = true; error = '';
  try { toast.success((await store.addProcesses(chosen, steps)).message); open = false; } catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">
 <Dialog.Header><Dialog.Title>New process</Dialog.Title><Dialog.Description>The product a customer asked to be made and the steps of making it, each at their price. Works linked to a step finish it.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={save}>
  <div class="grid gap-3 sm:grid-cols-2">
   <div class="field"><span class="label">Customer (blank: for stock)</span><Combobox label="Customer" placeholder="Search a customer by name, phone or code" options={customers} bind:value={customerId}/></div>
   <div class="field"><span class="label">Product ({store.metal.toLowerCase()})</span><Combobox label="Product" placeholder="Search a product by name or code" options={productOptions} bind:value={productId}/>
    {#if !products.length}<span class="label">No {store.metal.toLowerCase()} products yet. Add one under Products first.</span>{/if}</div>
  </div>
  {#if chosen?.processes?.length}<p class="label">{chosen.name} already has {chosen.processes.length} step{chosen.processes.length === 1 ? '' : 's'}; these go after them.</p>{/if}
  <div class="field"><span class="label">Add process</span><ProcessTypeQuickAdd {store} {writable} bind:value={picked} placeholder="Pick a process type to add it"/></div>
  {#if rows.length}<div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>#</th><th>Process</th><th>Work template</th><th class="num">Price (₹)</th><th></th></tr></thead><tbody>
   {#each rows as r, i (i)}<tr>
    <td class="text-muted-foreground tabular-nums">{(chosen?.processes?.length ?? 0) + i + 1}</td>
    <td class="font-medium">{r.name}</td>
    <td><select class="select h-8 min-w-40" aria-label={`Work template of ${r.name}`} bind:value={r.templateId}><option value="">None</option>{#each store.company.workTemplates ?? [] as t (t.id)}<option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>{/each}</select></td>
    <td class="num"><Input class="h-8 w-28 text-right" type="number" min="0" step="0.01" aria-label={`Price of ${r.name}`} bind:value={r.price} placeholder="0"/></td>
    <td class="text-right"><Button type="button" variant="ghost" size="icon-sm" class="text-destructive" aria-label={`Remove ${r.name}`} onclick={() => rows.splice(i, 1)}><Trash2/></Button></td>
   </tr>{/each}
   <tr class="font-semibold"><td></td><td colspan="2">Total</td><td class="num">{money(total)}</td><td></td></tr>
  </tbody></table></div>{:else}<p class="label rounded-md border border-dashed px-3 py-6 text-center">No processes yet. Pick a process type above; add a new one from the end of its list.</p>{/if}
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer><Button type="button" variant="ghost" onclick={() => open = false}>Cancel</Button><Button type="submit" disabled={busy || !rows.length || !productId}><Plus data-icon="inline-start"/>{busy ? 'Adding…' : `Add ${rows.length || ''} process${rows.length === 1 ? '' : 'es'}`}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
