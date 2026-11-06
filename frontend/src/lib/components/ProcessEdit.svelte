<script lang="ts">
 import { Save } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import Combobox from './Combobox.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { inMetal, partyOption, workTypes, type ERPRecord, type Process } from '$lib/types';
 // Changes a step's customer (as an Annex Enterprise job is made for one), its price and its work template. step: the one open, null shut.
 let { store, product, step = $bindable(null) }: { store: WorkspaceStore; product: ERPRecord; step?: Process | null } = $props();
 let customerId = $state(''); let price = $state<number | undefined>(); let templateId = $state(''); let busy = $state(false); let error = $state('');
 $effect(() => { if (step) { customerId = step.customerId ?? ''; price = step.ratePaise ? step.ratePaise / 100 : undefined; templateId = step.templateId ?? ''; error = ''; } });
 let customers = $derived(store.records.filter(r => r.kind === 'customers' && (inMetal(r, product.metal) || r.id === step?.customerId)).map(partyOption));
 async function save(e: SubmitEvent) {
  e.preventDefault(); if (!step) return;
  const ratePaise = Math.round((price || 0) * 100);
  if (ratePaise < 0) { error = 'The price cannot be below zero.'; return; }
  busy = true; error = '';
  try { toast.success((await store.changeProcess(product, step.id, { customerId, ratePaise, templateId })).message); step = null; }
  catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
</script>
<Dialog.Root open={!!step} onOpenChange={o => { if (!o) step = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Edit {step?.name}</Dialog.Title><Dialog.Description>{step?.code} on {product.name}. Who it is made for, what it costs them and the work template that does it.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={save}>
  <div class="field"><span class="label">Customer (optional)</span><Combobox label="Customer" placeholder="Search a customer, or leave blank for stock" options={customers} bind:value={customerId}/>
   {#if customerId}<button type="button" class="label justify-self-start hover:text-black hover:underline" onclick={() => customerId = ''}>Not for a customer</button>{/if}</div>
  <label class="field"><span class="label">Price (₹)</span><Input type="number" min="0" step="0.01" bind:value={price} placeholder="0"/></label>
  <label class="field"><span class="label">Work template</span><select class="select" bind:value={templateId}><option value="">None</option>{#each store.company.workTemplates ?? [] as t (t.id)}<option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>{/each}</select></label>
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer><Button type="button" variant="ghost" onclick={() => step = null}>Cancel</Button><Button type="submit" disabled={busy}><Save data-icon="inline-start"/>{busy ? 'Saving…' : 'Save'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
