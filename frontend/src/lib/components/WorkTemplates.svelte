<script lang="ts">
 import { Plus, Trash2, Save, Factory } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { titleWords } from '$lib/validate';
 import { workTypes, enterpriseWorks, type WorkTemplate, type WorkType } from '$lib/types';
 // The company's work templates: a name of its own (Wax Sitting, Ring Polish) on one of the work types: AnnexPrime's own ways of
 // working a work out, or one of Annex Enterprise's works with its fields and billing. Employees link to the ones they do.
 // A removed template leaves its works as they were.
 let { store, open = $bindable(false), writable }: { store: WorkspaceStore; open?: boolean; writable: boolean } = $props();
 let rows = $state<WorkTemplate[]>([]);
 let busy = $state(false); let error = $state('');
 $effect(() => { if (open) { rows = (store.company.workTemplates ?? []).map(t => ({ ...t })); error = ''; } });
 const used = (id: string) => store.records.filter(r => r.kind === 'employees' && r.templateIds?.includes(id)).length;
 const groups = [['AnnexPrime', (Object.keys(workTypes) as WorkType[]).filter(k => !workTypes[k].enterprise)], ['Annex Enterprise works', (Object.keys(workTypes) as WorkType[]).filter(k => workTypes[k].enterprise)]] as const;
 // One template for each Annex Enterprise work not yet here (by type or by name), named as in Enterprise.
 let missing = $derived(enterpriseWorks.filter(w => !rows.some(t => t.type === w.type || t.name.trim().toLowerCase() === w.name.toLowerCase())));
 function addEnterprise() { rows.push(...missing.map(w => ({ id: '', name: w.name, type: w.type }))); }
 async function save() {
  const list = rows.map(t => ({ ...t, name: titleWords(t.name) }));
  if (list.some(t => t.name.length < 2)) { error = 'Give each template a name of at least 2 characters.'; return; }
  if (new Set(list.map(t => t.name.toLowerCase())).size !== list.length) { error = 'Two templates have the same name.'; return; }
  busy = true; error = '';
  try { toast.success((await store.saveWorkTemplates(list)).message); open = false; } catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl">
 <Dialog.Header><Dialog.Title>Work templates</Dialog.Title><Dialog.Description>Name the kinds of work you give out and link each to a work type: AnnexPrime's net weight × rate, pieces × rate, difference + rate or many products, or one of Annex Enterprise's works (Wax, Diamond Sitting, Filing & Buff, Tree Work, Melting, Gold Plating, Solder, Nachak Cutting, Other Work), each with its own fields and billing. Link employees to their templates on the employee's form: picking the employee on a work then picks their template and fills in their last rates.</Dialog.Description></Dialog.Header>
 <fieldset class="grid gap-2" disabled={!writable || busy}>
  {#each rows as t, i (t.id || i)}<div class="grid grid-cols-[1fr_15rem_auto] items-center gap-2">
   <Input aria-label="Template name" maxlength={60} bind:value={t.name} placeholder="e.g. Wax Sitting"/>
   <select class="select" aria-label="Work type" bind:value={t.type}>{#each groups as [label, types] (label)}<optgroup {label}>{#each types as value (value)}<option {value}>{workTypes[value].label}</option>{/each}</optgroup>{/each}</select>
   <Button type="button" size="icon" variant="ghost" aria-label={`Remove ${t.name || 'template'}`} title={t.id && used(t.id) ? `${used(t.id)} employee(s) are linked to it` : undefined} onclick={() => rows.splice(i, 1)}><Trash2/></Button>
  </div>{:else}<p class="label">No templates yet.</p>{/each}
  <div class="flex flex-wrap gap-2">
   <Button type="button" variant="outline" onclick={() => rows.push({ id: '', name: '', type: 'weight' as WorkType })}><Plus data-icon="inline-start"/>Add template</Button>
   <Button type="button" variant="outline" disabled={!missing.length} title={missing.length ? `Adds ${missing.map(w => w.name).join(', ')}` : 'Every Annex Enterprise work has a template'} onclick={addEnterprise}><Factory data-icon="inline-start"/>Add Annex Enterprise works{missing.length ? ` (${missing.length})` : ''}</Button>
  </div>
 </fieldset>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 <Dialog.Footer>{#if writable}<Button type="button" disabled={busy} onclick={save}><Save data-icon="inline-start"/>{busy ? 'Saving…' : 'Save templates'}</Button>{:else}<p class="label">Only people who can enter works can change templates.</p>{/if}</Dialog.Footer>
</Dialog.Content></Dialog.Root>
