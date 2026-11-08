<script lang="ts">
 import { Plus, Tags, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Card from '$lib/components/ui/card';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { titleWords } from '$lib/validate';
 import { money, workTypes, processTemplate, processProfit, type ProcessType } from '$lib/types';
 // Process types, as in Annex Enterprise: a reusable catalogue of making steps (Wax, Diamond Sitting, Filing & Buff…), each optionally
 // linked to the work template that does it (Wax on net weight × rate) and with its usual price. Products get their steps from it; removing
 // one leaves products as they are.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let types = $derived(store.company.processTypes ?? []);
 let name = $state(''); let templateId = $state(''); let price = $state<number | undefined>(); let cost = $state<number | undefined>(); let error = $state(''); let busy = $state(false);
 // A template of the same name (Wax for Wax) when none is picked.
 const sameName = (n: string) => (store.company.workTemplates ?? []).find(w => w.name.toLowerCase() === n.toLowerCase())?.id ?? '';
 // The steps of this name on products, and how many are pending, in process and done.
 const stepsOf = (t: ProcessType) => store.records.filter(r => r.kind === 'products').flatMap(r => (r.processes ?? []).filter(p => p.name === t.name));
 const tally = (t: ProcessType) => { const all = stepsOf(t); return { all: all.length, running: all.filter(p => p.status === 'in-process').length, done: all.filter(p => p.status === 'done').length }; };
 async function save(list: ProcessType[], done?: () => void) {
  busy = true; error = '';
  try { toast.success((await store.saveProcessTypes(list)).message); done?.(); } catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
 function add(e: SubmitEvent) {
  e.preventDefault();
  const n = titleWords(name);
  if (n.length < 2) { error = 'Enter a process type name (at least 2 characters).'; return; }
  if (types.some(t => t.name.toLowerCase() === n.toLowerCase())) { error = 'A process type with this name already exists.'; return; }
  void save([...types, { id: '', name: n, templateId: templateId || sameName(n), ratePaise: Math.round((price || 0) * 100), employeeRatePaise: Math.round((cost || 0) * 100) }], () => { name = ''; templateId = ''; price = undefined; cost = undefined; });
 }
 function remove(t: ProcessType) { void save(types.filter(x => x.id !== t.id)); }
</script>
<Card.Root>
 <Card.Header>
  <Card.Title class="flex items-center gap-2"><Tags class="size-5"/>Process types</Card.Title>
  <Card.Description>Reusable process catalogue: add these to any product. Link a type to the work template that does it, so a work on that template offers its processes first.</Card.Description>
 </Card.Header>
 <Card.Content class="grid gap-4">
  {#if writable}<form class="grid gap-3 sm:grid-cols-2 lg:grid-cols-5 lg:items-end" onsubmit={add}>
   <label class="field"><span class="label">Process name</span><Input maxlength={60} placeholder="e.g. Gold Plating" bind:value={name}/></label>
   <label class="field"><span class="label">Linked work template (optional)</span><select class="select" bind:value={templateId}><option value="">None</option>{#each store.company.workTemplates ?? [] as t (t.id)}<option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>{/each}</select></label>
   <label class="field"><span class="label">Customer rate (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" placeholder="0" bind:value={price}/></label>
   <label class="field"><span class="label">Employee rate (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" placeholder="0" bind:value={cost}/></label>
   <Button type="submit" disabled={busy}><Plus data-icon="inline-start"/>Add type</Button>
  </form>{/if}
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <!-- A table of the catalogue: each type's work template, usual rates and what it earns, and its steps on products by status. -->
  {#if types.length}<div class="overflow-x-auto rounded-lg border px-2"><table class="data-table w-full"><thead><tr>
   <th>Process type</th><th>Work template</th><th class="num">Customer rate</th><th class="num">Employee rate</th><th class="num">Profit</th><th class="num">Steps</th><th class="num">In process</th><th class="num">Done</th>{#if writable}<th class="no-print"></th>{/if}
  </tr></thead><tbody>
   {#each types as t (t.id)}{@const n = tally(t)}{@const tpl = processTemplate(store.company, t)}<tr>
    <td class="font-medium">{t.name}</td>
    <td>{#if tpl}{tpl.name}<div class="label">{workTypes[tpl.type]?.label ?? tpl.type}</div>{:else}<span class="label">None</span>{/if}</td>
    <td class="num">{t.ratePaise ? money(t.ratePaise) : '—'}</td><td class="num">{t.employeeRatePaise ? money(t.employeeRatePaise) : '—'}</td>
    <td class="num">{t.ratePaise || t.employeeRatePaise ? money(processProfit(t)) : '—'}</td>
    <td class="num">{n.all}</td><td class="num">{n.running}</td><td class="num">{n.done}</td>
    {#if writable}<td class="no-print text-right"><Button type="button" variant="ghost" size="icon-sm" class="text-muted-foreground hover:text-destructive" aria-label={`Remove ${t.name}`} title={n.all ? `Products keep their ${n.all} step(s)` : 'Remove'} disabled={busy} onclick={() => remove(t)}><X/></Button></td>{/if}
   </tr>{/each}
  </tbody></table></div>
  {:else}<p class="label">No process types yet.</p>{/if}
 </Card.Content>
</Card.Root>
