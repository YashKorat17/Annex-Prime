<script lang="ts">
 import { Plus, Tags, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Card from '$lib/components/ui/card';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Badge } from '$lib/components/ui/badge';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { titleWords } from '$lib/validate';
 import { money, workTypes, processTemplate, type ProcessType } from '$lib/types';
 // Process types, as in Annex Enterprise: a reusable catalogue of making steps (Wax, Diamond Sitting, Filing & Buff…), each optionally
 // linked to the work template that does it (Wax on net weight × rate) and with its usual price. Products get their steps from it; removing
 // one leaves products as they are.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let types = $derived(store.company.processTypes ?? []);
 let name = $state(''); let templateId = $state(''); let price = $state<number | undefined>(); let cost = $state<number | undefined>(); let error = $state(''); let busy = $state(false);
 // A template of the same name (Wax for Wax) when none is picked.
 const sameName = (n: string) => (store.company.workTemplates ?? []).find(w => w.name.toLowerCase() === n.toLowerCase())?.id ?? '';
 // How many products hold a step of this name.
 const onProducts = (t: ProcessType) => store.records.filter(r => r.kind === 'products' && r.processes?.some(p => p.name === t.name)).length;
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
  <div class="flex flex-wrap gap-2">
   {#each types as t (t.id)}
    <span class="inline-flex items-center gap-1.5 rounded-full border bg-muted px-3 py-1.5 text-sm font-medium" title={onProducts(t) ? `On ${onProducts(t)} product(s)` : undefined}>
     {t.name}
     {#if processTemplate(store.company, t)}<Badge variant="secondary">{processTemplate(store.company, t)?.name}</Badge>{/if}
     {#if t.ratePaise}<Badge title="Customer rate">{money(t.ratePaise)}</Badge>{/if}{#if t.employeeRatePaise}<Badge variant="outline" title="Employee rate">Emp {money(t.employeeRatePaise)}</Badge>{/if}
     {#if writable}<Button type="button" variant="ghost" size="icon-xs" class="-mr-1 text-muted-foreground hover:text-destructive" aria-label={`Remove ${t.name}`} disabled={busy} onclick={() => remove(t)}><X/></Button>{/if}
    </span>
   {:else}<p class="label">No process types yet.</p>{/each}
  </div>
 </Card.Content>
</Card.Root>
