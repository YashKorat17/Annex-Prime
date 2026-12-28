<script lang="ts">
 import { untrack } from 'svelte';
 import { Plus, Trash2, Check, Factory } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { titleWords } from '$lib/validate';
 import { workTypes, enterpriseWorks, defaultWorkDays, legacyType, type WorkTemplate, type WorkType } from '$lib/types';
 import { loadWorkDue, type TemplateDue } from '$lib/ai';
 // The company's work templates: a name of its own (Wax, Ring Polish) on one of the work types, which says how a work on it is worked
 // out, and the days its works take to come back. Every template takes many products. Annex Enterprise's works come in as templates on
 // those types (Wax on pieces × rate + weight × rate…). Employees link to the ones they do. A removed template leaves its works as they
 // were; a process type on it loses the link. Days are where a template starts: once its works come back, the days they took (learned
 // on the server, workdue.rs) take over, and each row shows what it has learned.
 let { store, open = $bindable(false), writable }: { store: WorkspaceStore; open?: boolean; writable: boolean } = $props();
 let rows = $state<WorkTemplate[]>([]);
 let busy = $state(false); let error = $state('');
 // A template on a type that is no longer one (Annex Enterprise's, from before they became templates) opens on the type its work maps to.
 const known = (t: WorkTemplate): WorkType => legacyType(t.type) in workTypes ? legacyType(t.type) as WorkType : enterpriseWorks.find(w => w.name.toLowerCase() === t.name.toLowerCase())?.type ?? 'weight';
 let learned = $state<TemplateDue[]>([]);
 $effect(() => { if (open) { rows = (store.company.workTemplates ?? []).map(t => ({ ...t, type: known(t) })); error = ''; loadWorkDue().then(r => learned = r.templates).catch(() => learned = []); } });
 const lesson = (t: WorkTemplate) => { const l = t.id ? learned.find(x => x.templateId === t.id) : undefined; if (!l?.learned) return t.id ? 'No finished work with a return date yet: its works are given these days.' : '';
  return `Learned from ${l.learned} finished work${l.learned === 1 ? '' : 's'}: about ${l.days.toLocaleString('en-IN')} days for ${l.usualGrams.toLocaleString('en-IN')} g${l.perTenGrams ? `, +${l.perTenGrams.toLocaleString('en-IN')} a day each 10 g more` : ''}${l.learned < 6 ? ' (still leaning on the days you set)' : ''}.`; };
 // How many employees are linked to each template: the list of employees loads when the dialog opens.
 $effect(() => { if (open) untrack(() => void store.need(['employees']).catch(() => { /* the count is a hint */ })); });
 const used = (id: string) => store.records.filter(r => r.kind === 'employees' && r.templateIds?.includes(id)).length;
 // One template for each Annex Enterprise work not yet here by name, named as in Enterprise, on the type that works it out; one here by
 // that name on another type moves to Enterprise's (its saved works keep theirs).
 const same = (t: WorkTemplate) => enterpriseWorks.find(w => w.name.toLowerCase() === t.name.trim().toLowerCase());
 let missing = $derived(enterpriseWorks.filter(w => !rows.some(t => t.name.trim().toLowerCase() === w.name.toLowerCase())));
 let differ = $derived(rows.filter(t => same(t) && same(t)!.type !== t.type));
 function addEnterprise() { for (const t of differ) t.type = same(t)!.type; rows.push(...missing.map(w => ({ id: '', name: w.name, type: w.type }))); }
 async function save() {
  const list = rows.map(t => ({ ...t, name: titleWords(t.name), days: t.days ? Math.round(t.days) : undefined }));
  if (list.some(t => t.days !== undefined && (t.days < 1 || t.days > 365))) { error = 'A template’s days are 1–365; blank gives ' + defaultWorkDays + '.'; return; }
  if (list.some(t => t.name.length < 2)) { error = 'Give each template a name of at least 2 characters.'; return; }
  if (new Set(list.map(t => t.name.toLowerCase())).size !== list.length) { error = 'Two templates have the same name.'; return; }
  busy = true; error = '';
  try { toast.success((await store.saveWorkTemplates(list)).message); open = false; } catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl">
 <Dialog.Header><Dialog.Title>Work templates</Dialog.Title><Dialog.Description>Name the kinds of work you give out and give each one a work type: net weight × rate, pieces × rate, pieces × rate + net weight × rate (both at once), or difference + rate. Every template takes many products, picked from your products or typed by name. Days: how long its works usually take to come back (blank: {defaultWorkDays}); a work saved without its net weight or pieces is unfinished and shows at the top of Works until then, and once works come back the days they took take over. “Add Annex Enterprise works” adds Wax (pieces and weight at once), Diamond Sitting, Tree Work, Nachak Cutting, Filing & Buff and Other Work (pieces × rate), Melting, Gold Plating and Solder (net weight × rate), and moves templates of those names to those types; you can change any of them. Link employees to their templates on the employee's form: picking the employee on a work then picks their template and fills in their last rates.</Dialog.Description></Dialog.Header>
 <fieldset class="grid gap-2" disabled={!writable || busy}>
  {#if rows.length}<div class="label hidden grid-cols-[1fr_15rem_5.5rem_auto] gap-2 sm:grid"><span>Name</span><span>Work type</span><span>Days</span><span class="w-9"></span></div>{/if}
  {#each rows as t, i (t.id || i)}{const note = $derived(lesson(t))}<div class="grid grid-cols-[1fr_5.5rem_auto] items-center gap-2 sm:grid-cols-[1fr_15rem_5.5rem_auto]">
   <Input class="col-span-3 sm:col-span-1" aria-label="Template name" maxlength={60} bind:value={t.name} placeholder="e.g. Wax"/>
   <NativeSelect class="w-full" aria-label="Work type" bind:value={t.type}>{#each Object.entries(workTypes) as [value, w] (value)}<option {value}>{w.label}</option>{/each}</NativeSelect>
   <Input aria-label={`Days ${t.name || 'its works'} take`} title="Days its works usually take to come back" type="number" min="1" max="365" step="1" inputmode="numeric" placeholder={`${defaultWorkDays} days`} bind:value={t.days}/>
   <Button type="button" size="icon" variant="ghost" aria-label={`Remove ${t.name || 'template'}`} title={t.id && used(t.id) ? `${used(t.id)} employee(s) are linked to it` : undefined} onclick={() => rows.splice(i, 1)}><Trash2/></Button>
   {#if note}<p class="label col-span-full -mt-1">{note}</p>{/if}
  </div>{:else}<p class="label">No templates yet.</p>{/each}
  <div class="flex flex-wrap gap-2">
   <Button type="button" variant="outline" onclick={() => rows.push({ id: '', name: '', type: 'weight' as WorkType })}><Plus data-icon="inline-start"/>Add template</Button>
   <Button type="button" variant="outline" disabled={!missing.length && !differ.length} title={missing.length || differ.length ? [...missing, ...differ.map(same)].map(w => `${w!.name} (${workTypes[w!.type].label})`).join(', ') : 'Every Annex Enterprise work has a template on its type'} onclick={addEnterprise}><Factory data-icon="inline-start"/>Add Annex Enterprise works{missing.length + differ.length ? ` (${missing.length + differ.length})` : ''}</Button>
  </div>
 </fieldset>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 <Dialog.Footer>{#if writable}<Button type="button" disabled={busy} onclick={save}><Check data-icon="inline-start"/>{busy ? 'Saving…' : 'Save templates'}</Button>{:else}<p class="label">Only people who can enter works can change templates.</p>{/if}</Dialog.Footer>
</Dialog.Content></Dialog.Root>
