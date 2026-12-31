<script lang="ts">
 import { workShown } from '$lib/rateunit.svelte';
 import * as Table from '$lib/components/ui/table';
 import { ChevronDown, ChevronRight, Eye, Pencil, Plus, Trash2, Hourglass, Merge, PackageCheck, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import TableMenu from './TableMenu.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import { loadWorkDue, type WorkDue } from '$lib/ai';
 import { money, grams, dateLabel, workCell, workTypes, workDetail, canEdit, canDelete, editLock, deleteLock, processStatuses, processHref, selfCustomer, selfLabel, isCommission, commissionType, worksByStep, workBilled, type ERPRecord, type Company, type Process, type ProcessStatus } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 import { whyNotMerge } from '$lib/mergeworks';
 import { shown as look } from '$lib/shown.svelte';
 import MergeWorks from './MergeWorks.svelte';
 // Works as in Annex Enterprise: a tab for each work template with its type's own columns, and two views. Records: one row a work.
 // Grouped: one row a job (a product made for one customer) and employee, with the entries, weight, pieces and amount added up, opening to
 // the works it holds; Return adds the next work to it with the employee, template and process filled in. Works on no process group by
 // employee alone. Groups are worked out from the works, never stored, so an edit or delete can never leave a stale total.
 // chosen: the works ticked to delete together (by id, so ticks on another page, tab or closed group stay); tick adds or takes ids;
 // removeChosen asks to delete them all, after one confirmation that lists them; merge makes one work of them (MergeWorks).
 let { rows, records, company, writable, remove, chosen = [], tick = () => {}, removeChosen = () => {}, merge, menu = () => [] }: { rows: ERPRecord[]; records: ERPRecord[]; company: Company; writable: boolean; remove: (r: ERPRecord) => void; chosen?: string[]; tick?: (ids: string[], on: boolean) => void; removeChosen?: () => void; merge?: (ids: string[], date: string) => Promise<{ message: string }>; menu?: (r: ERPRecord) => MenuList } = $props();
 // Right-click a work (long-press on a phone) for its menu: each is marked with its place in rows.
 let at = $derived(new Map(rows.map((x, i) => [x.id, i])));
 const size = 15;
 // Come back to (Back), the board stands as it was left.
 const memory = pageMemory<{ tab: string; view: 'records' | 'grouped'; page: number; open: Record<string, boolean>; who: string }>('works'), was = memory.was;
 let tab = $state(was?.tab ?? 'all'); let view = $state<'records' | 'grouped'>(was?.view ?? 'records'); let page = $state(was?.page ?? 1); let open = $state<Record<string, boolean>>({ ...was?.open });
 let templates = $derived(company.workTemplates ?? []);
 const noTemplate = (r: ERPRecord) => !isCommission(r) && !templates.some(t => t.id === r.templateId);
 const inTab = (r: ERPRecord, id: string) => id === 'all' || (id === commissionType ? isCommission(r) : id === 'none' ? noTemplate(r) : !isCommission(r) && r.templateId === id);
 let tabs = $derived([
  { id: 'all', label: 'All' }, ...templates.map(t => ({ id: t.id, label: t.name })),
  ...(rows.some(isCommission) ? [{ id: commissionType, label: 'Commissions' }] : []), ...(rows.some(noTemplate) ? [{ id: 'none', label: 'No template' }] : []),
 ].map(t => ({ ...t, count: rows.filter(r => inTab(r, t.id)).length })));
 // Unfinished works (open: their net weight or pieces not in yet) come first, the latest due first among them; the API works out each one's
 // expected days from the template's finished works (workdue.rs), loaded again whenever an unfinished work changes.
 let due = $state<Record<string, WorkDue>>({}); let dueToday = $state('');
 let openKey = $derived(rows.filter(r => r.open).map(r => `${r.id}:${r.rev ?? ''}:${r.date}`).join(','));
 $effect(() => { if (!openKey) { due = {}; return; } let live = true; loadWorkDue().then(d => { if (live) { due = Object.fromEntries(d.works.map(w => [w.id, w])); dueToday = d.today; } }).catch(() => {}); return () => { live = false; }; });
 const byDue = (a: ERPRecord, b: ERPRecord) => (due[b.id]?.late ?? 0) - (due[a.id]?.late ?? 0) || (due[a.id]?.dueDate ?? '').localeCompare(due[b.id]?.dueDate ?? '') || a.date.localeCompare(b.date);
 // Employee tabs: everyone with works here, each with how many of theirs are unfinished (given out, not back), those with some first.
 let who = $state(was?.who ?? 'all');
 $effect(() => memory.keep({ tab, view, page, open: { ...open }, who }));
 let people = $derived.by(() => {
  const by = new Map<string, { id: string; name: string; open: number; count: number }>();
  for (const r of rows) { if (!r.customerId) continue; const p = by.get(r.customerId) ?? { id: r.customerId, name: r.customerName || 'Employee', open: 0, count: 0 }; p.count++; if (r.open) p.open++; by.set(r.customerId, p); }
  return [...by.values()].sort((a, b) => Number(!b.open) - Number(!a.open) || a.name.localeCompare(b.name));
 });
 let openAll = $derived(rows.filter(r => r.open).length);
 $effect(() => { if (who !== 'all' && !people.some(p => p.id === who)) who = 'all'; });
 let list = $derived(rows.filter(r => inTab(r, tab) && (who === 'all' || r.customerId === who)).sort((a, b) => Number(!!b.open) - Number(!!a.open) || (a.open && b.open ? byDue(a, b) : 0)));
 let unfinished = $derived(list.filter(r => r.open));
 let lateCount = $derived(unfinished.filter(r => r.status !== 'draft' && (due[r.id]?.late ?? 0) > 0).length);
 let pendingCount = $derived(unfinished.filter(r => r.status === 'draft').length);
 const daysTo = (d: string) => Math.round((Date.parse(d) - Date.parse(dueToday)) / 86400000);
 const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;
 // Where a work stands against its due date, and how its days were worked out.
 function dueState(r: ERPRecord) {
  // Saved as pending: nothing is posted for it, whatever is filled in, until it is finished.
  if (r.status === 'draft') return { text: 'Pending', tone: 'border-blue-500/40 bg-blue-500/10 text-blue-700' };
  const d = due[r.id]; if (!d) return { text: 'Unfinished', tone: 'border-amber-500/50 bg-amber-500/15 text-amber-800' };
  if (d.late > 0) return { text: `${plural(d.late, 'day')} late`, tone: 'border-red-500/50 bg-red-500/15 text-red-700' };
  const left = dueToday ? daysTo(d.dueDate) : d.days;
  return left <= 0 ? { text: 'Due today', tone: 'border-amber-500/50 bg-amber-500/15 text-amber-800' } : { text: `Due in ${plural(left, 'day')}`, tone: 'bg-white' };
 }
 const dueBasis = (r: ERPRecord) => { const d = due[r.id]; if (!d) return ''; const pace = Math.round((d.pace - 1) * 100);
  return `${d.learned ? `learned from ${plural(d.learned, 'finished work')}` : 'the template’s starting days'}${pace ? ` · ${r.customerName || 'this employee'} is usually ${Math.abs(pace)}% ${pace > 0 ? 'slower' : 'faster'}` : ''}`; };
 const templateName = (r: ERPRecord) => templates.find(t => t.id === r.templateId)?.name ?? r.name;
 // A template's tab shows its type's own columns; date, name, comment and amount have places of their own. Other tabs show one Work column.
 // A work's products are left out here (a work can hold many, a line each, which made rows too tall); they show on the work's own page.
 let template = $derived(templates.find(t => t.id === tab));
 let fields = $derived(template ? (workTypes[template.type]?.fields ?? []).filter(f => !['date', 'name', 'notes', 'amountPaise', 'workItems'].includes(f.key)) : []);
 const show = workShown;
 const align = (type: string) => type === 'grams' || type === 'rupees' ? 'num' : '';
 // The product step a work is linked to, and its job: the product and the customer it is made for.
 const productOf = (r: ERPRecord) => r.processProductId ? records.find(x => x.id === r.processProductId) : undefined;
 const stepOf = (r: ERPRecord): Process | undefined => productOf(r)?.processes?.find(p => p.id === r.processId);
 const customerName = (id?: string) => id === selfCustomer ? selfLabel : id ? records.find(x => x.kind === 'customers' && x.id === id)?.name ?? '' : '';
 const piecesOf = (r: ERPRecord) => (r.pieceRows ?? []).reduce((s, p) => s + p.pieces, 0);
 // The weight a work is billed on: its net weight, else the weight given (difference work).
 const weightOf = (r: ERPRecord) => r.netMg || r.weightMg || 0;
 const tone = (s?: ProcessStatus) => s === 'done' ? 'border-emerald-500/50 bg-emerald-500/15 text-emerald-700' : s === 'in-process' ? 'border-amber-500/50 bg-amber-500/15 text-amber-800' : 'bg-white';
 // A work's actual profit from its process: what the customer pays for what it did (its share of the step; see workBilled) less its amount.
 // None for works on no process or on the company's own steps (Self).
 let byStep = $derived(worksByStep(records));
 const earned = (r: ERPRecord) => { const step = stepOf(r); return step && r.status !== 'draft' && step.customerId !== selfCustomer ? workBilled(company, step, r, byStep.get(step.id) ?? []) : undefined; };
 interface Group { key: string; product?: ERPRecord; customerId: string; employeeId: string; employee: string; works: ERPRecord[]; weight: number; pieces: number; amount: number; billed: number; billedWorks: number; running: number; done: number; first: string; last: string }
 let groups = $derived.by(() => {
  const out = new Map<string, Group>();
  for (const r of list) {
   const product = productOf(r), step = stepOf(r), key = `${product?.id ?? ''}|${step?.customerId ?? ''}|${r.customerId}`;
   let g = out.get(key);
   if (!g) out.set(key, g = { key, product, customerId: step?.customerId ?? '', employeeId: r.customerId, employee: r.customerName, works: [], weight: 0, pieces: 0, amount: 0, billed: 0, billedWorks: 0, running: 0, done: 0, first: r.date, last: r.date });
   g.works.push(r); g.weight += weightOf(r); g.pieces += piecesOf(r); g.amount += r.amountPaise;
   const b = earned(r); if (b !== undefined) { g.billed += b; g.billedWorks += r.amountPaise; }
   if (r.date < g.first) g.first = r.date; if (r.date > g.last) g.last = r.date;
  }
  // A group's steps, each once: how many are in process and done. Newest work first.
  for (const g of out.values()) {
   const steps = new Map<string, Process>();
   for (const w of g.works) { const s = stepOf(w); if (s) steps.set(s.id, s); }
   for (const s of steps.values()) { if (s.status === 'done') g.done++; else if (s.status === 'in-process') g.running++; }
   g.works.sort((a, b) => b.date.localeCompare(a.date));
  }
  // Groups still at work first (every step done: finished), the latest work first within.
  const finished = (g: Group) => g.done > 0 && !g.running;
  return [...out.values()].sort((a, b) => Number(finished(a)) - Number(finished(b)) || b.last.localeCompare(a.last));
 });
 let count = $derived(view === 'grouped' ? groups.length : list.length);
 let shown = $derived(Math.min(page, Math.max(1, Math.ceil(count / size))));
 let pageRows = $derived(list.slice((shown - 1) * size, shown * size));
 let pageGroups = $derived(groups.slice((shown - 1) * size, shown * size));
 let totals = $derived(list.reduce((t, r) => { const b = earned(r); t.weight += weightOf(r); t.pieces += piecesOf(r); t.amount += r.amountPaise; if (b !== undefined) { t.billed += b; t.billedWorks += r.amountPaise; } return t; }, { weight: 0, pieces: 0, amount: 0, billed: 0, billedWorks: 0 }));
 // Return: the group's next work, with its employee, its latest work's template and, while that step is open, its process.
 function returnHref(g: Group) {
  const latest = g.works[0], step = stepOf(latest), q = new URLSearchParams({ employee: g.employeeId });
  if (latest.templateId && !isCommission(latest)) q.set('template', latest.templateId);
  if (g.product) q.set('product', g.product.id);
  if (step && step.status !== 'done') q.set('process', step.id);
  return `/works/new?${q}`;
 }
 const span = (g: Group) => g.first === g.last ? dateLabel(g.last) : `${dateLabel(g.first)} – ${dateLabel(g.last)}`;
 function pick(id: string) { tab = id; page = 1; }
 // Only works that can be deleted tick; the box of a page or group ticks those of its works that can.
 const deletable = (r: ERPRecord) => writable && canDelete(r);
 let chosenWorks = $derived(rows.filter(r => chosen.includes(r.id))); let chosenCount = $derived(chosenWorks.length);
 // Why the ticked works cannot be one, said beside the button, as a phone shows no title on a button that is off.
 let apart = $derived(whyNotMerge(chosenWorks)); let mergeOpen = $state(false);
 const allTicked = (list: ERPRecord[]) => { const ok = list.filter(deletable); return ok.length > 0 && ok.every(r => chosen.includes(r.id)); };
 const someTicked = (list: ERPRecord[]) => list.some(r => chosen.includes(r.id)) && !allTicked(list);
 const tickAll = (list: ERPRecord[], on: boolean) => tick(list.filter(deletable).map(r => r.id), on);
</script>
<!-- How many of an employee's works are unfinished, on their tab. -->
{#snippet badge(n: number)}{#if n}<span class="ml-1 grid min-w-5 place-items-center rounded-full bg-amber-500 px-1.5 text-[11px] leading-5 font-semibold text-white tabular-nums" title={`${n} unfinished`} aria-label={`${n} unfinished`}>{n}</span>{/if}{/snippet}
{#snippet job(r: ERPRecord)}{const product=$derived(productOf(r))}{const step=$derived(stepOf(r))}
 {#if product && step}<a class="font-medium hover:underline" href={`/products/${product.id}`}>{product.name}</a><div class="label">{step.code ? `${step.code} · ` : ''}{step.name}{customerName(step.customerId) ? ` · for ${customerName(step.customerId)}` : ''}</div>
 {:else}<span class="label">—</span>{/if}
{/snippet}
{#snippet profit(billed: number | undefined, amount: number)}{#if billed === undefined}<span class="label">—</span>{:else}<span class={['font-medium', billed - amount < 0 ? 'text-red-700' : 'text-emerald-700']} title={`The customer pays ${money(billed)}`}>{money(billed - amount)}</span>{/if}{/snippet}
{#snippet status(r: ERPRecord)}{const step=$derived(stepOf(r))}
 {#if r.open}{const s=$derived(dueState(r))}<span class={['mr-1 rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap', s.tone]} title={dueBasis(r)}>{s.text}</span>{/if}
 {#if step}<span class={['rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap', tone(step.status)]}>{processStatuses[step.status]}{step.workId === r.id ? ' here' : ''}</span>{:else}<span class="label">Not linked</span>{/if}
{/snippet}
{#snippet box(r: ERPRecord)}<Checkbox class="relative z-10" aria-label={`Select ${r.code}`} title={deletable(r) ? 'Select to merge or delete with others' : writable ? deleteLock(r) : 'Your role cannot delete'} disabled={!deletable(r)} checked={chosen.includes(r.id)} onCheckedChange={v => tick([r.id], v)}/>{/snippet}
{#snippet actions(r: ERPRecord)}<div class="flex justify-end gap-0.5">
 <Button variant="ghost" size="icon-sm" href={`/works/${r.id}`} aria-label={`View ${r.code}`} title="View"><Eye/></Button>
 {#if writable && canEdit(r)}<Button variant="ghost" size="icon-sm" href={`/works/${r.id}/edit`} aria-label={`Edit ${r.code}`} title="Edit"><Pencil/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be edited`} title={writable ? editLock(r) : 'Your role cannot edit'}><Pencil/></Button>{/if}
 {#if writable && canDelete(r)}<Button variant="ghost" size="icon-sm" aria-label={`Delete ${r.code}`} title="Delete" onclick={() => remove(r)}><Trash2/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be deleted`} title={writable ? deleteLock(r) : 'Your role cannot delete'}><Trash2/></Button>{/if}
</div>{/snippet}

<TableMenu {rows} {menu} class="mt-4 grid gap-3">
 {#if unfinished.length}<section class="grid gap-2 rounded-lg border border-amber-500/40 bg-amber-50/60 p-3" aria-label="Unfinished works">
  <div class="flex flex-wrap items-baseline justify-between gap-2"><h2 class="flex items-center gap-2 font-semibold"><Hourglass class="size-4"/>Unfinished works <span class="label tabular-nums">{unfinished.length}{lateCount ? ` · ${lateCount} late` : ''}{pendingCount ? ` · ${pendingCount} pending` : ''}</span></h2><span class="label">Given out and not back: fill in the net weight or pieces when they come back. A pending work counts once it is finished.</span></div>
  <ul class="grid max-h-96 gap-1 overflow-y-auto">{#each unfinished as r (r.id)}{const d=$derived(due[r.id])}{const s=$derived(dueState(r))}
   <li data-menu={at.get(r.id)} class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 rounded-md bg-white px-3 py-2 text-sm md:grid-cols-[7rem_minmax(0,1fr)_minmax(0,12rem)_6rem_minmax(0,14rem)_auto_auto]">
    <a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a>
    <span class="col-start-1 min-w-0 truncate md:col-start-auto"><span class="font-medium">{templateName(r)}</span>{r.customerName ? ` · ${r.customerName}` : ''}</span>
    <span class="label col-start-1 truncate md:col-start-auto">Given {dateLabel(r.date)}</span>
    <span class="col-start-1 tabular-nums md:col-start-auto md:text-right">{grams(r.weightMg)}</span>
    <span class="label col-start-1 md:col-start-auto" title={dueBasis(r)}>{d ? `${plural(d.days, 'day')} · by ${dateLabel(d.dueDate)}` : 'Working out its days…'}{d ? ` · ${dueBasis(r)}` : ''}</span>
    <span class={['col-start-2 row-start-1 justify-self-end rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap md:col-start-auto md:row-start-auto', s.tone]}>{s.text}</span>
    {#if writable && canEdit(r)}<Button class="col-start-2 row-start-2 justify-self-end md:col-start-auto md:row-start-auto" variant="outline" size="sm" href={`/works/${r.id}/edit`} title="Fill in what came back"><PackageCheck data-icon="inline-start"/>Finish</Button>{:else}<span></span>{/if}
   </li>{/each}</ul>
 </section>{/if}
 {#if people.length > 1}<Tabs.Root value={who} onValueChange={v => { if (v) { who = v; page = 1; } }} class="no-print min-w-0">
  <Tabs.List class="no-scrollbar w-full justify-start overflow-x-auto" aria-label="Employees">
   <Tabs.Trigger value="all" class="shrink-0">All employees{@render badge(openAll)}</Tabs.Trigger>
   {#each people as p (p.id)}<Tabs.Trigger value={p.id} class="shrink-0" title={`${p.count} work${p.count === 1 ? '' : 's'}${p.open ? `, ${p.open} unfinished` : ''}`}>{p.name}{@render badge(p.open)}</Tabs.Trigger>{/each}
  </Tabs.List>
 </Tabs.Root>{/if}
 <div class="no-print flex flex-wrap items-center justify-between gap-2">
  <Tabs.Root value={tab} onValueChange={v => { if (v) pick(v as typeof tab) }} class="max-w-full min-w-0">
   <Tabs.List variant="line" class="no-scrollbar w-full justify-start overflow-x-auto" aria-label="Work templates">
    {#each tabs as t (t.id)}<Tabs.Trigger value={t.id} class="shrink-0">{t.label} <span class="label tabular-nums">{t.count}</span></Tabs.Trigger>{/each}
   </Tabs.List>
  </Tabs.Root>
  <div class="flex items-center gap-2">
   <ToggleGroup.Root type="single" variant="outline" size="sm" value={view} onValueChange={v => { if (v) { view = v as typeof view; page = 1; } }} aria-label="View">
    {#each [['records', 'Records'], ['grouped', 'Grouped']] as [v, label] (v)}<ToggleGroup.Item value={v}>{label}</ToggleGroup.Item>{/each}
   </ToggleGroup.Root>
   {#if writable}<Button href={`/works/new?${new URLSearchParams({ ...(template ? { template: template.id } : {}), ...(who !== 'all' ? { employee: who } : {}) })}`}><Plus data-icon="inline-start"/>New {template?.name ?? 'work'}</Button>{/if}
  </div>
 </div>
 {#if writable && chosenCount}<div class="select-bar no-print" role="region" aria-label="Selected works">
  <span class="font-medium">{chosenCount} work{chosenCount === 1 ? '' : 's'} selected</span>
  <span class="label">· {money(chosenWorks.reduce((t, r) => t + r.amountPaise, 0))}</span>
  {#if merge && apart}<span class="label basis-full text-pretty sm:basis-auto">{apart}</span>{/if}
  <div class="ml-auto flex gap-2"><Button variant="ghost" size="sm" onclick={() => tick(chosen, false)}><X data-icon="inline-start"/>Clear</Button>{#if merge}<Button variant="outline" size="sm" disabled={!!apart} title={apart || 'Make one work of these'} onclick={() => mergeOpen = true}><Merge data-icon="inline-start"/>Merge{apart ? '' : ` ${chosenCount}`}</Button>{/if}<Button variant="destructive" size="sm" onclick={removeChosen}><Trash2 data-icon="inline-start"/>Delete {chosenCount}</Button></div>
 </div>{/if}

 {#if view === 'records'}
  <!-- Phones: a card a work; wider screens and printing: the table. Only the one that shows is made (shown.svelte.ts). -->
  {#if pageRows.length && look.cards}<div class="grid gap-2 md:hidden print:hidden">{#each pageRows as r (r.id)}{const step=$derived(stepOf(r))}
   <article data-menu={at.get(r.id)} class={['record-card', chosen.includes(r.id) && 'ring-2 ring-red-500/60']}>
    <div class="flex items-start justify-between gap-3">{#if writable}<span class="pt-1">{@render box(r)}</span>{/if}<div class="min-w-0 flex-1"><a class="block truncate font-semibold after:absolute after:inset-0 after:rounded-lg" href={`/works/${r.id}`}>{r.code}</a><div class="label truncate">{r.customerName || '—'} · {dateLabel(r.date)}</div></div><div class="shrink-0 text-right font-semibold tabular-nums">{money(r.amountPaise)}</div></div>
    <div class="label truncate">{r.name}{workDetail(r, show) ? ` · ${workDetail(r, show)}` : ''}</div>
    {#if step}<div class="flex min-w-0 items-center gap-2">{@render status(r)}<span class="label truncate">{productOf(r)?.name} · {step.name}</span></div>{/if}
   </article>{/each}</div>{/if}
  {#if look.table || !pageRows.length}<div class={['overflow-x-auto rounded-lg border px-2', pageRows.length && 'hidden md:block print:block']}>
   {#if pageRows.length}<Table.Root class="data-table w-full"><thead><tr>
    {#if writable}<th class="no-print w-8"><Checkbox aria-label="Select every work on this page that can be deleted" disabled={!pageRows.some(deletable)} checked={allTicked(pageRows)} indeterminate={someTicked(pageRows)} onCheckedChange={v => tickAll(pageRows, !!v)}/></th>{/if}
    <th>Reference</th><th>Date</th><th>Employee</th><th>Job</th>
    {#if template}{#each fields as f (f.key)}<th class={align(f.type)}>{f.label}{f.unit ? ` (${f.unit})` : ''}</th>{/each}{:else}<th>Work</th>{/if}
    <th class="num">Amount</th><th class="num" title="What the customer pays for the work, less its amount">Profit</th><th>Status</th><th class="no-print text-right">Actions</th>
   </tr></thead><tbody>
    {#each pageRows as r (r.id)}<tr data-menu={at.get(r.id)} class={[chosen.includes(r.id) && 'bg-red-50/60']}>
     {#if writable}<td class="no-print">{@render box(r)}</td>{/if}
     <td><a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a><div class="label">{r.name}</div></td>
     <td class="whitespace-nowrap">{dateLabel(r.date)}</td>
     <td class="font-medium">{r.customerName || '—'}{#if r.notes}<div class="label max-w-56 truncate font-normal">{r.notes}</div>{/if}</td>
     <td class="min-w-40">{@render job(r)}</td>
     {#if template}{#each fields as f (f.key)}<td class={align(f.type)}>{workCell(r, f, show)}</td>{/each}{:else}<td class="min-w-48">{workDetail(r, show)}</td>{/if}
     <td class="num font-semibold">{money(r.amountPaise)}</td><td class="num">{@render profit(earned(r), r.amountPaise)}</td><td>{@render status(r)}</td><td class="no-print">{@render actions(r)}</td>
    </tr>{/each}
   </tbody></Table.Root>
   {:else}<p class="label px-4 py-12 text-center">No {template?.name ?? ''} works{rows.length ? ' here' : ' yet'}.</p>{/if}
  </div>{/if}
 {:else}
  <p class="label">One row a job and employee: the works one employee hands back on one product made for a customer, added up. Works on no process group by employee.</p>
  <div class="overflow-x-auto rounded-lg border px-2">
   {#if pageGroups.length}<Table.Root class="data-table w-full"><thead><tr>{#if writable}<th class="no-print w-8"><Checkbox aria-label="Select every work in the groups on this page that can be deleted" disabled={!pageGroups.some(g => (g?.works ?? []).some(deletable))} checked={allTicked((pageGroups ?? []).flatMap(g => g?.works ?? []))} indeterminate={someTicked((pageGroups ?? []).flatMap(g => g?.works ?? []))} onCheckedChange={v => tickAll((pageGroups ?? []).flatMap(g => g?.works ?? []), !!v)}/></th>{/if}<th class="w-8"></th><th>Job</th><th>Employee</th><th class="num">Entries</th><th class="num">Weight</th><th class="num">Pieces</th><th class="num">Amount</th><th class="num" title="What the customer pays for these works, less their amount">Profit</th><th>Status</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
    {#each pageGroups as g (g.key)}
     <tr class={[allTicked(g.works) && 'bg-red-50/60']}>
      {#if writable}<td class="no-print"><Checkbox aria-label={`Select the works of this group (${g.works.length})`} disabled={!g.works.some(deletable)} checked={allTicked(g.works)} indeterminate={someTicked(g.works)} onCheckedChange={v => tickAll(g.works, !!v)}/></td>{/if}
      <td><Button variant="ghost" size="icon-sm" aria-expanded={!!open[g.key]} aria-label={open[g.key] ? 'Close group' : 'Open group'} onclick={() => open[g.key] = !open[g.key]}>{#if open[g.key]}<ChevronDown/>{:else}<ChevronRight/>{/if}</Button></td>
      <td class="min-w-40">{#if g.product}<a class="font-medium hover:underline" href={processHref(g.product.id, g.customerId)} title="Open the process">{g.product.name}</a><div class="label">{g.product.code}{customerName(g.customerId) ? ` · for ${customerName(g.customerId)}` : ''}</div>{:else}<span class="font-medium">No job</span>{/if}<div class="label">{span(g)}</div></td>
      <td class="font-medium">{g.employee || '—'}</td>
      <td class="num">{g.works.length}</td><td class="num">{grams(g.weight)}</td><td class="num">{g.pieces.toLocaleString('en-IN')}</td><td class="num font-semibold">{money(g.amount)}</td><td class="num">{@render profit(g.billedWorks || g.billed ? g.billed : undefined, g.billedWorks)}</td>
      <td><div class="flex flex-wrap gap-1">{#if g.running}<span class={['rounded-full border px-2 py-0.5 text-xs font-medium', tone('in-process')]}>{g.running} in process</span>{/if}{#if g.done}<span class={['rounded-full border px-2 py-0.5 text-xs font-medium', tone('done')]}>{g.done} done</span>{/if}{#if !g.running && !g.done}<span class="label">{g.product ? 'Pending' : 'Not linked'}</span>{/if}</div></td>
      <td class="no-print text-right">{#if writable}<Button variant="outline" size="sm" href={returnHref(g)} title="Add the next work to this group"><Plus data-icon="inline-start"/>Return</Button>{/if}</td>
     </tr>
     {#if open[g.key]}<tr class="bg-muted/40"><td></td>{#if writable}<td></td>{/if}<td colspan="9" class="p-2"><div class="grid gap-1">
      {#each g.works as r (r.id)}<div data-menu={at.get(r.id)} class={['grid items-center gap-3 rounded-md bg-white px-3 py-1.5 text-sm', writable ? 'grid-cols-[1rem_6.5rem_6rem_minmax(0,1fr)_auto_7rem_auto]' : 'grid-cols-[6.5rem_6rem_minmax(0,1fr)_auto_7rem_auto]', chosen.includes(r.id) && 'ring-1 ring-red-500/60']}>
       {#if writable}{@render box(r)}{/if}<span class="label whitespace-nowrap">{dateLabel(r.date)}</span><a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a>
       <span class="min-w-0 truncate">{r.name}{workDetail(r, show) ? ` · ${workDetail(r, show)}` : ''}{r.notes ? ` · ${r.notes}` : ''}</span>
       {@render status(r)}<span class="num font-semibold">{money(r.amountPaise)}</span>
       {#if writable && canEdit(r)}<Button variant="ghost" size="icon-sm" href={`/works/${r.id}/edit`} aria-label={`Edit ${r.code}`}><Pencil/></Button>{:else}<span></span>{/if}
      </div>{/each}
     </div></td></tr>{/if}
    {/each}
   </tbody><tfoot><tr class="font-semibold">{#if writable}<td class="no-print"></td>{/if}<td></td><td>{groups.length} group{groups.length === 1 ? '' : 's'}</td><td></td><td class="num">{list.length}</td><td class="num">{grams(totals.weight)}</td><td class="num">{totals.pieces.toLocaleString('en-IN')}</td><td class="num">{money(totals.amount)}</td><td class="num">{@render profit(totals.billedWorks || totals.billed ? totals.billed : undefined, totals.billedWorks)}</td><td colspan="2"></td></tr></tfoot></Table.Root>
   {:else}<p class="label px-4 py-12 text-center">Nothing to group yet: works you save show up here, added up by job and employee.</p>{/if}
  </div>
 {/if}
 <div class="no-print flex flex-wrap items-center justify-between gap-2"><span class="label">{count ? `${(shown - 1) * size + 1}–${Math.min(shown * size, count)} of ${count} ${view === 'grouped' ? 'groups' : 'works'}` : '0 records'}{view === 'records' && list.length ? ` · ${money(totals.amount)} in all` : ''}</span><div class="flex gap-2"><Button variant="outline" size="sm" disabled={shown === 1} onclick={() => page = shown - 1}>Previous</Button><Button variant="outline" size="sm" disabled={shown * size >= count} onclick={() => page = shown + 1}>Next</Button></div></div>
</TableMenu>
{#if merge}<MergeWorks bind:open={mergeOpen} works={chosenWorks} {merge} done={() => tick(chosen, false)}/>{/if}
