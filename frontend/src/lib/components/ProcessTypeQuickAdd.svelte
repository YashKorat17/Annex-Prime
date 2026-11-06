<script lang="ts">
 import { Save } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { titleWords } from '$lib/validate';
 import { workTypes, processTemplate } from '$lib/types';
 // The process types to pick from, with one more choice at the end: "Add new process type…", which opens a small form (the same fields as
 // the Process types tab on Products) instead of going there. A new type joins the catalogue and is picked. value: the picked type's name.
 let { store, value = $bindable(''), writable, placeholder = 'Select a process' }: { store: WorkspaceStore; value?: string; writable: boolean; placeholder?: string } = $props();
 const ADD = '__add__';
 let types = $derived(store.company.processTypes ?? []);
 let open = $state(false); let name = $state(''); let templateId = $state(''); let price = $state<number | undefined>(); let cost = $state<number | undefined>(); let busy = $state(false); let error = $state('');
 // "Add new" opens the form and leaves the picker on what it showed.
 function pick(box: HTMLSelectElement) { if (box.value !== ADD) { value = box.value; return; } box.value = value; name = ''; templateId = ''; price = undefined; cost = undefined; error = ''; open = true; }
 async function create(e: SubmitEvent) {
  e.preventDefault();
  const n = titleWords(name);
  if (n.length < 2) { error = 'The name needs at least 2 characters.'; return; }
  if (types.some(t => t.name.toLowerCase() === n.toLowerCase())) { error = 'A process type with this name already exists.'; return; }
  busy = true; error = '';
  try { await store.saveProcessTypes([...types, { id: '', name: n, templateId: templateId || ((store.company.workTemplates ?? []).find(w => w.name.toLowerCase() === n.toLowerCase())?.id ?? ''), ratePaise: Math.round((price || 0) * 100), employeeRatePaise: Math.round((cost || 0) * 100) }]); toast.success(`Process type ${n} added`); value = n; open = false; }
  catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
</script>
<select class="select w-full" aria-label="Process type" value={value} onchange={e => pick(e.currentTarget)}>
 <option value="" disabled>{placeholder}</option>
 {#each types as t (t.id)}<option value={t.name}>{t.name}{processTemplate(store.company, t) ? ` · ${processTemplate(store.company, t)?.name}` : ''}</option>{/each}
 {#if writable}<option value={ADD}>+ Add new process type…</option>{/if}
</select>
<Dialog.Root bind:open><Dialog.Content class="sm:max-w-sm">
 <Dialog.Header><Dialog.Title>New process type</Dialog.Title><Dialog.Description>It joins the process catalogue and is picked here.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={create}>
  <label class="field"><span class="label">Name</span><Input maxlength={60} bind:value={name} placeholder="e.g. Wax"/></label>
  <label class="field"><span class="label">Work template</span><select class="select" bind:value={templateId}><option value="">None</option>{#each store.company.workTemplates ?? [] as t (t.id)}<option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>{/each}</select></label>
  <div class="grid grid-cols-2 gap-3"><label class="field"><span class="label">Customer rate (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={price}/></label><label class="field"><span class="label">Employee rate (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={cost}/></label></div>
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer><Button type="button" variant="ghost" onclick={() => open = false}>Cancel</Button><Button type="submit" disabled={busy}><Save data-icon="inline-start"/>{busy ? 'Saving…' : 'Save'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
